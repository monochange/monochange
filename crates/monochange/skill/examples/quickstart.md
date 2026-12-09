# Quickstart: npm packages

Scaffold and inspect the workspace:

```bash
monochange init
monochange step validate
monochange discover --format json
```

A clean minimal config for two npm packages with changeset and manifest linting enabled. Every `lockfile_commands` entry is a table with a `command` field:

```toml
#:schema https://monochange.github.io/monochange/schemas/monochange.schema.json

[defaults]
package_type = "npm"
parent_bump = "patch"

[package."@acme/api"]
path = "packages/api"

[package."@acme/ui"]
path = "packages/ui"

[ecosystems.npm]
enabled = true
lockfile_commands = [
	# `cwd` is relative to the workspace root and defaults to the root.
	{ command = "pnpm install --lockfile-only" },
]

[lints]
use = ["changesets/recommended", "npm/recommended"]
```

Create release intent, check lints, and preview the plan without writing files:

```bash
monochange create --package @acme/api --bump minor --reason "Add webhook filters"
monochange check
monochange next
monochange preview --diff
```

`monochange create` runs `monochange step create-change-file`, `monochange next` runs `monochange step display-versions`, and `monochange preview` runs `monochange step prepare-release --dry-run`.
