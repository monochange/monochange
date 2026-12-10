# Subagents and MCP

monochange ships two assistant-facing surfaces:

- `monochange subagents <target...>` generates repo-local agent, subagent, or rule files for supported harnesses
- `monochange mcp` starts a stdio MCP server so assistants can call monochange tools directly

## Classify changes before writing changesets

Run the JSON form when an agent needs to decide release intent:

```bash
monochange change classify --detection-level semantic --format json --dependency-propagation public
```

The report compares the pull request candidate with both the default branch and each package's latest release. It separates the current `proposedChangesetBump` from the accumulated `releaseFloor`, and every major or minor proposal links to specific findings. Read [Change classification](../reference/change-classification.md) for the full report contract and coverage limits.

After writing or updating the changesets, validate high-confidence evidence:

```bash
monochange changeset validate --api --format markdown
```

Package addition and removal findings use complete, high-confidence endpoint evidence. TypeScript packages can also produce complete, high-confidence declaration evidence in semantic mode when their compiler inputs are available. Other ecosystem source findings and TypeScript fallbacks remain advisory. Add `--strict` only when the repository wants every proposal to fail CI on a changeset mismatch.

## Install the CLI and skill

Install the CLI:

```bash
npm install -g @monochange/cli
monochange --help
```

Install the bundled skill into the current project:

```bash
monochange help skill
monochange skill
monochange skill read configuration
monochange skill install --dir ./.claude/skills/monochange
```

The skill ships inside the binary, so it needs no network access or npm install. `monochange skill read` serves any bundled topic as raw Markdown, and `monochange skill install --dir` writes the whole tree into an agent runtime's skills directory.

<!-- {=assistantSkillBundleContents} -->

The bundled skill (`monochange skill`, `monochange skill read <topic>`, or `monochange skill install --dir <path>`) is organized in layers so assistants load only what they need:

- `SKILL.md`: concise entrypoint and topic router for agents
- `skills/reference.md`: end-to-end operational reference with examples
- `skills/readme.md`: index of focused topic guides
- `skills/adoption.md`: repository setup-depth questions and configuration patterns
- `skills/artifact-types.md`: matching changelog writing style to libraries, CLIs, apps, and services
- `skills/change-classification.md`: release-aware API and CLI surface classification and severity decisions
- `skills/changesets.md`: changeset authoring, multi-stream routing, and lifecycle rules
- `skills/changeset-guide.md`: practical authoring craft for high-signal release notes
- `skills/ci-gatekeeper.md`: conditional CI gating (`monochange ci`), rigor/default matrices, and verification loops
- `skills/commands.md`: complete built-in CLI command and step catalog
- `skills/configuration.md`: `monochange.toml` and `.monochange/overrides.toml` configuration reference
- `skills/ecosystems.md`: Cargo, npm/pnpm/Yarn/Bun, Dart/Flutter, Python, Go, Swift, CocoaPods, Gradle, and GitHub Actions behavior
- `skills/feedback.md`: product feedback SDKs (Web, React Native, Flutter), hosted iframe, and `@monochange/feedback-worker`
- `skills/linting.md`: `[lints]` presets, `monochange check`, autofixes, and scoped overrides
- `skills/mcp.md`: stdio MCP server (`monochange mcp`), all 12 tools, safety boundaries, and best practices
- `skills/multi-package-publishing.md`: monorepo tag, workflow, rate-limit, and package-boundary publishing patterns
- `skills/release-workflows.md`: rolling release PRs, frozen release cuts (`strategy = "cut"`), prereleases, GitHub App, and repairable releases
- `skills/trusted-publishing.md`: OIDC trusted publishing setup for npm, crates.io, pub.dev, and PyPI
- `examples/readme.md`: agent-grade scenario walkthroughs (quickstart, mixed workspace, release PR, publishing, MCP & CI)

<!-- {/assistantSkillBundleContents} -->

## Generate repo-local subagents

Start with:

```bash
monochange help subagents
monochange subagents claude
monochange subagents pi codex
monochange subagents --all --dry-run --format json
```

Supported targets include:

- `claude`
- `vscode`
- `copilot`
- `pi`
- `codex`
- `cursor`

Generated subagents are CLI-first. They should prefer:

1. `monochange`
2. `npx -y @monochange/cli`

MCP config generation is optional and only emitted for targets with a stable repo-local MCP config format.

## MCP configuration

Typical client configuration:

<!-- {=mcpConfigSnippet} -->

```json
{
	"mcpServers": {
		"monochange": {
			"command": "monochange",
			"args": ["mcp"]
		}
	}
}
```

<!-- {/mcpConfigSnippet} -->

Start the server manually with:

```bash
monochange mcp
```

`monochange subagents` keeps MCP secondary. The generated files tell agents to prefer the CLI first and use MCP as an optional structured fallback.

## Recommended repo-local guidance

Keep instructions like these close to your project guidance:

<!-- {=assistantRepoGuidance} -->

- Read `monochange.toml` (and `.monochange/overrides.toml` if present) before proposing release or CI changes.
- Run `monochange step validate` and `monochange check` before and after release-affecting edits.
- Use `monochange discover --format json` (or `monochange_discover`) to inspect package ids, group ownership, and dependency edges.
- Use `monochange step diagnose-changesets --format json` (or `monochange_diagnostics`) for a structured view of pending changesets with git and review provenance.
- Run `monochange change classify --detection-level semantic --format json --dependency-propagation public` before writing release intent; trace each proposed bump to its finding ids and review advisory or partial results.
- Use `monochange_lint_catalog` and `monochange_lint_explain` (or `monochange lint list` / `monochange lint explain`) instead of guessing lint options.
- Author changesets with `monochange create` (or `monochange_change`), one audience stream per `.changeset/*.md` file.
- Use `monochange step prepare-release --dry-run --format json` (or `monochange preview --diff`) before mutating release state.
- Use `monochange skill` and `monochange skill read <topic>` whenever you need offline reference material directly from the binary.
- Gitignore only `.monochange/local/`. Never ignore `.monochange/` as a whole: release records, prerelease state, CI memory, and `.monochange/overrides.toml` are committed state.

<!-- {/assistantRepoGuidance} -->

## Current MCP tools

The MCP server is JSON-first and focuses on reviewable operations:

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

These tools are designed to help assistants inspect the workspace, write explicit release intent, and preview release effects before a human or CI system performs mutating follow-up commands.

`monochange_analyze_changes` and `monochange_validate_changeset` provide semantic analysis across **Cargo, npm, and Dart/Flutter** packages. They surface ecosystem-specific evidence such as Rust public API diffs, JS/TS export changes, `package.json` export metadata, and `pubspec.yaml` dependency or plugin-platform changes, then validate authored changesets against that semantic model.

<!-- {=mcpIntegrationBestPractices} -->

### Best practices for MCP integration

`monochange mcp` exposes a JSON-first stdio Model Context Protocol server designed around an explicit **inspect → classify → author → verify → preview** safety boundary:

- **11 of the 12 tools are strictly read-only or dry-run.** Only `monochange_change` writes to disk (creating a `.changeset/*.md` file). None of the MCP tools commit, push, create tags, open pull requests, or publish to registries.
- **Prefer the CLI when shell access is available, and use MCP for structured tool-calling harnesses.** Both surfaces share the same Rust engine. Generated repo-local subagents (`monochange subagents`) treat the CLI as primary and MCP as an optional structured fallback.
- **Watch the CLI snapshot boundary in `monochange_classify_changes`.** For safety inside unattended MCP servers, `monochange_classify_changes` runs with `skip_cli_snapshots = true` so it never executes arbitrary external snapshot commands configured under `[package.<id>].cli`. When a repository declares CLI snapshot emitters, run `monochange change classify --detection-level semantic --format json --dependency-propagation public` (or `monochange api diff`) via the CLI to include CLI-surface findings.
- **Follow the deterministic agent loop:**
  1. Read `monochange.toml` (and `.monochange/overrides.toml` if present), then call `monochange_validate` and `monochange_discover` to learn exact package ids, group ownership, and configured changelog streams/types.
  2. Call `monochange_classify_changes` with `detection_level: "semantic"` and `dependency_propagation: "public"` to separate the PR's incremental impact (`proposedChangesetBump`) from the cumulative `releaseFloor` since the latest release. Trace every proposed bump back to finding ids and inspect partial/advisory evidence before accepting it.
  3. Call `monochange_change` to author one audience-specific `.changeset/*.md` file per stream (targeting leaf package ids rather than group ids unless the change is truly group-owned; pass `caused_by` when documenting dependency-only follow-up).
  4. Call `monochange_validate_changeset` and `monochange_validate` to confirm target ids, stream consistency, and diff alignment.
  5. Call `monochange_release_preview` or `monochange_release_manifest` to verify resulting versions, rendered release notes, and changed files before handing off to human review or CI.
- **Keep MCP tool queries scoped.** Pass an explicit `path` when operating in multi-root or worktree setups, use `monochange_lint_catalog` / `monochange_lint_explain` instead of guessing lint rule options, and use `monochange_diagnostics` when auditing pending changesets and their linked commits/PRs/issues.
- **Use the offline embedded skill when external skill files are not mounted.** Any agent with access to the CLI can run `monochange skill` and `monochange skill read <topic>` (for example `monochange skill read mcp`, `monochange skill read configuration`, or `monochange skill read ci-gatekeeper`) to load the complete skill bundle directly from the binary with zero network access.

<!-- {/mcpIntegrationBestPractices} -->

When you need full changeset context, including the introduced commit, linked PR, and related issues, use `monochange step diagnose-changesets --format json` (or `monochange_diagnostics`). It returns stable workspace-relative paths and structured records that agents can parse without reading raw markdown files.
