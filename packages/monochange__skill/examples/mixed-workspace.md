# Mixed-ecosystem workspace (Cargo + npm + Python)

A polyglot repository where a Rust core crate and its TypeScript SDK share one synchronized version and tag, while a Python helper package releases independently.

```toml
#:schema https://monochange.github.io/monochange/schemas/monochange.schema.json

[defaults]
parent_bump = "patch"

[defaults.changelog]
path = "{{ path }}/CHANGELOG.md"
format = "keep_a_changelog"

[package.acme_core]
path = "crates/acme_core"
type = "cargo"
versioned_files = ["Cargo.toml"]

[package."@acme/sdk"]
path = "packages/sdk"
type = "npm"

[package.acme-py]
path = "packages/py"
type = "python"
tag = true
release = true
version_format = "namespaced"

[[package.acme-py.versioned_files]]
path = "packages/py/pyproject.toml"
type = "python"
fields = ["version"]

[group.sdk]
packages = ["acme_core", "@acme/sdk"]
tag = true
release = true
version_format = "primary"
changelog = { path = "CHANGELOG.md", format = "keep_a_changelog" }

[ecosystems.cargo]
enabled = true

[ecosystems.npm]
enabled = true
lockfile_commands = [{ command = "pnpm install --lockfile-only" }]

[ecosystems.python]
enabled = true

[lints]
use = ["changesets/recommended", "cargo/recommended", "npm/recommended"]
```

Validate, lint, and preview without writing files:

```bash
monochange format --check
monochange step validate
monochange check
monochange discover --format json
monochange preview --diff
```

Notice how `acme-py` explicitly declares `fields = ["version"]` on its typed `versioned_files` entry so `pyproject.toml` receives its own version bump alongside dependency updates, while `acme_core` and `@acme/sdk` share the `primary` `v1.2.3` tag owned by `[group.sdk]`.
