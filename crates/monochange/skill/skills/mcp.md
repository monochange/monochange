# MCP integration and agent tooling

`monochange` exposes three complementary agent interfaces from the same Rust binary:

1. **CLI (`monochange ...`)**: primary interface when shell access is available, with `--format json`, `--jq`, and `--progress-format json`.
2. **Embedded offline skill (`monochange skill`)**: serves every skill topic directly from the binary with zero network access (`monochange skill read <topic>`).
3. **Stdio MCP server (`monochange mcp`)**: JSON-first Model Context Protocol server for tool-calling agent harnesses.

## MCP client configuration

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

To generate repo-local subagent definitions (and optional MCP configs for harnesses with a stable config format):

```bash
monochange subagents claude codex cursor
monochange subagents --all --dry-run --format json
```

Supported subagent targets: `claude`, `vscode`, `copilot`, `pi`, `codex`, `cursor`.

## Available MCP tools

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

### Tool parameters and mutation boundary

| Tool                            | Mutates disk?                      | Key parameters                                                                                                                    |
| ------------------------------- | ---------------------------------- | --------------------------------------------------------------------------------------------------------------------------------- |
| `monochange_validate`           | No                                 | `path?`                                                                                                                           |
| `monochange_discover`           | No                                 | `path?`                                                                                                                           |
| `monochange_diagnostics`        | No                                 | `path?`, `changeset?: string[]`                                                                                                   |
| `monochange_change`             | **Yes** (writes `.changeset/*.md`) | `path?`, `package: string[]`, `bump`, `reason`, `version?`, `type?`, `caused_by?: string[]`, `details?`, `output?`                |
| `monochange_release_preview`    | No (dry-run)                       | `path?`                                                                                                                           |
| `monochange_release_manifest`   | No (dry-run)                       | `path?`                                                                                                                           |
| `monochange_affected_packages`  | No                                 | `path?`, `changed_paths: string[]`, `labels?: string[]`                                                                           |
| `monochange_lint_catalog`       | No                                 | _(none)_                                                                                                                          |
| `monochange_lint_explain`       | No                                 | `id: string`                                                                                                                      |
| `monochange_analyze_changes`    | No                                 | `path?`, `frame?` (`"working"`, `"staged"`, `"base...head"`, `"pr:target,source"`), `detection_level?`, `max_suggestions?`        |
| `monochange_classify_changes`   | No                                 | `path?`, `base?`, `head?`, `release?`, `packages?: string[]`, `detection_level?`, `include_unchanged?`, `dependency_propagation?` |
| `monochange_validate_changeset` | No                                 | `path?`, `changeset_path: string`                                                                                                 |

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

## Choosing between CLI and MCP

- **Use MCP** when running inside a sandboxed or tool-restricted agent harness, when you want structured JSON responses with typed schemas without shell escaping, or when calling `monochange_change` with `caused_by`.
- **Use CLI** when you need:
  - CLI command-surface snapshot diffing (`monochange change classify` without `skip_cli_snapshots`, or `monochange api diff`),
  - autofixing lints (`monochange check --fix`),
  - formatting config (`monochange format`),
  - rendering a specific audience output (`monochange notes --output <id>`),
  - running repository-defined `[cli.*]` workflows (`monochange run <name>`),
  - running conditional CI gating (`monochange ci decide` / `verify` / `check`),
  - preparing, committing, tagging, or publishing releases (within user authorization).
