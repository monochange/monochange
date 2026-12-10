# Linting (`monochange check`)

`monochange check` runs workspace validation plus all configured changeset and manifest lint rules under `[lints]` in `monochange.toml`.

Use `monochange step validate` for fast config/target validation alone. Use `monochange check` (and `monochange check --fix` for safe autofixes) whenever manifest metadata, dependency hygiene, or changeset quality matters.

## Commands and MCP equivalents

```bash
monochange check
monochange check --fix
monochange check --format json
monochange lint list --format json
monochange lint explain cargo/recommended
```

MCP equivalents:

- `monochange_lint_catalog`: list all registered rules and presets.
- `monochange_lint_explain`: explain one rule or preset, including options and remediation.

## Presets at a glance

| Preset                   | Purpose                                                                                                                                                        |
| ------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `changesets/recommended` | Enforces H1 summary (`changesets/summary`), non-repetitive description (`changesets/summary-description`), and inline frontmatter (`changesets/prefer-inline`) |
| `cargo/baseline`         | Gentle onboarding warnings for internal workspace deps, publishable deps, required fields, and unlisted private crates                                         |
| `cargo/recommended`      | Balanced Cargo manifest policy (correctness errors + style warnings)                                                                                           |
| `cargo/strict`           | Promotes `cargo/dependency-field-order` and `cargo/sorted-dependencies` to `error`                                                                             |
| `npm/baseline`           | Gentle onboarding warnings for duplicate deps, required fields, root prod deps, and unlisted private packages                                                  |
| `npm/recommended`        | Balanced npm-family policy (`npm/workspace-protocol` stays `off` by default; enable it explicitly or use `npm/strict`)                                         |
| `npm/strict`             | Promotes `npm/workspace-protocol` and `npm/sorted-dependencies` to `error`                                                                                     |
| `dart/baseline`          | Gentle onboarding warnings for SDK constraint, required fields (`description`, `repository`), git deps, and unlisted private packages                          |
| `dart/recommended`       | Balanced Dart/Flutter metadata, publishability, and SDK hygiene                                                                                                |
| `dart/strict`            | Enforces modern SDK bounds, dependency overrides, internal path/workspace version consistency, Flutter metadata consistency, and sorted assets/deps            |

## Configuration pattern

```toml
[lints]
use = ["changesets/recommended", "cargo/recommended", "npm/recommended", "dart/recommended"]
exclude = ["examples/**", "fixtures/**"]

[lints.rules]
"cargo/internal-dependency-workspace" = "error"
"npm/workspace-protocol" = "error"
"changesets/types/breaking" = { level = "error", min_body_chars = 60, require_code_block = true }

[[lints.scopes]]
name = "published cargo packages"
match = { ecosystems = ["cargo"], managed = true, publishable = true }
rules = { "cargo/required-package-fields" = "error" }
```

Rules accept either a severity (`"error"`, `"warning"`, `"off"`) or a table `{ level = "...", ...options }`. Autofixes validate every whole-manifest rewrite against the ecosystem parser before writing so invalid files are never produced.

<!-- {=manifestRepositoryLintReadmeSummary} -->

### Repository Lints

monochange includes opt-in repository URL lint rules for Cargo, Dart, and npm-family manifests:

```toml
[lints.rules]
"cargo/manifest-repository" = "error"
"dart/manifest-repository" = "error"
"npm/manifest-repository" = "error"
```

These rules compare each manifest's `repository` field with the repository configured under `[source]` in `monochange.toml`. Root-level packages use the base repository URL, while packages in subdirectories use `{repo_url}/tree/{default_branch}/{relative_package_dir}`. Run `monochange check --fix` to insert or update repository fields; there is no per-rule `fix` option.

Cargo also resolves `repository = { workspace = true }` by reading the root manifest's `[workspace.package].repository` (falling back to root `[package].repository`). If you intentionally want to allow workspace inheritance without validating the package-specific URL, configure:

```toml
[lints.rules]
"cargo/manifest-repository" = { level = "error", allow_workspace_inheritance = true }
```

For full rule-by-rule behavior, see the manifest linting reference and `monochange lint explain <rule-id>`.

<!-- {/manifestRepositoryLintReadmeSummary} -->

Run `monochange check` before release previews and before merging configuration or manifest edits.
