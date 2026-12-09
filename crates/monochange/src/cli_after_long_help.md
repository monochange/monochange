<!-- {=projectCliAfterLongHelp} -->

### Quick Start

1. Generate a starter `monochange.toml` for your workspace:

```bash
monochange init
```

Run `monochange format` after editing `monochange.toml` to keep sections, packages, groups, and CLI workflows in canonical order.

2. Validate configuration, manifests, and changesets:

```bash
monochange step validate
monochange check
```

3. Discover package ids, dependency edges, and groups:

```bash
monochange discover --format json
```

4. Author a changeset and preview the release plan without mutating files:

```bash
monochange create --package <id> --bump patch --reason "describe the change"
monochange next
monochange preview --diff
```

5. Run built-in steps directly with `monochange step <name>`, or run repository-defined `[cli.<name>]` workflows with `monochange run <name>`.

### Offline Agent Skill & MCP

The full `monochange` reference skill is embedded inside this binary — no external skill install or network access is required:

```bash
monochange skill                        # read the main skill entrypoint and topic list
monochange skill read <topic>           # read any bundled topic (e.g. commands, configuration, mcp, ci-gatekeeper)
monochange skill install --dir <path>   # install the full skill bundle into an agent skills directory
monochange mcp                          # start the stdio MCP server (12 structured tools)
monochange subagents claude codex       # generate repo-local subagent definitions
```

Run `monochange help <command>` or `monochange help step <name>` for command-specific flags and examples.

<!-- {/projectCliAfterLongHelp} -->
