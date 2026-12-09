# Ecosystems

`monochange` translates native package manifests across nine ecosystems into one release-planning graph.

## Capability matrix

<!-- {=ecosystemsCapabilityMatrix} -->

| Ecosystem      | Package type      | Discovery sources                                                                                        | Version and dependency updates                                                             | Lockfile behavior                                                                                                                                                                                                             | Built-in registry publishing              |
| -------------- | ----------------- | -------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------- |
| Cargo          | `cargo`           | `Cargo.toml` workspaces and standalone crates                                                            | `Cargo.toml` package versions and internal dependency requirements                         | Direct `Cargo.lock` rewrite by default; configure `cargo generate-lockfile`, `cargo check`, or another command when you need package-manager resolution                                                                       | `crates.io`                               |
| npm-family     | `npm`             | npm workspaces, pnpm workspaces, Yarn workspaces, Bun workspaces, and standalone `package.json` packages | `package.json` versions and dependency ranges                                              | Direct `package-lock.json`, `pnpm-lock.yaml` (including pnpm 12 two-document lockfiles), `yarn.lock` (Classic and Berry), `bun.lock`, and `bun.lockb` updates by default; command overrides support package-manager refreshes | `npm`                                     |
| Dart / Flutter | `dart`, `flutter` | Dart and Flutter workspaces plus standalone `pubspec.yaml` packages                                      | `pubspec.yaml` versions and dependency ranges                                              | Direct `pubspec.lock` update by default; configure `dart pub get` or `flutter pub get` when you need full solver refreshes                                                                                                    | `pub.dev`                                 |
| Python         | `python`          | uv workspaces, Poetry projects, and standalone `pyproject.toml` packages                                 | PEP 621 `[project]` and Poetry `[tool.poetry]` package versions plus dependency specifiers | Infers `uv lock` for `uv.lock` and `poetry lock` for `poetry.lock`; unknown Python lockfiles are skipped                                                                                                                      | `pypi`                                    |
| Go             | `go`              | Standalone `go.mod` modules                                                                              | Internal `require` directives in `go.mod`; package versions stay in VCS tags               | Infers `go mod tidy` so the Go toolchain refreshes `go.mod` and `go.sum` checksum data                                                                                                                                        | Go module proxy via VCS tags              |
| GitHub Actions | `github_actions`  | Configured `[package.<id>]` declarations with `action.yml` (or `action.yaml`) in the package directory   | Releases are git tags; a sibling `package.json` `version` field is synced when present     | Not applicable                                                                                                                                                                                                                | Tag and GitHub release                    |
| Swift          | `swift`           | `Package.swift` manifests                                                                                | `Package.swift` carries no version field; releases are repository tags                     | Not applicable                                                                                                                                                                                                                | Tag and provider release                  |
| CocoaPods      | `cocoapods`       | `.podspec` and `.podspec.json` manifests                                                                 | `s.version` declarations in podspecs, including JSON podspecs                              | Not applicable                                                                                                                                                                                                                | `cocoapods_trunk`                         |
| Gradle         | `gradle`          | `gradle.properties` manifests declaring `VERSION_NAME`                                                   | `VERSION_NAME` (and configured extra keys) in `gradle.properties`                          | Not applicable                                                                                                                                                                                                                | `maven_central` (Sonatype Central Portal) |

<!-- {/ecosystemsCapabilityMatrix} -->

Built-in registry publishing targets each ecosystem's canonical public registry. Set `mode = "external"` on `[ecosystems.<name>.publish]` or `[package.<id>.publish]` for private registries or custom CI publication jobs.

## Discovery filtering vs. auto-discovery

- `[ecosystems.<name>]` `enabled = false`, `roots = [...]`, and `exclude = [...]` actively filter `monochange discover`.
- `[ecosystems.<name>.auto_discover]` `include` and `exclude` control which discovered packages are automatically registered in resolved configuration (`monochange config`), without removing explicit `[package.<id>]` tables.
- Verify resolved package registrations with `monochange config --format json` and raw workspace inventory with `monochange discover --format json`.

## Ecosystem-specific rules

### Cargo (`type = "cargo"`)

- Package ids come from `Cargo.toml` crate names; default internal dependency prefix is empty (`""`).
- `Cargo.lock` is rewritten directly by default; set `lockfile_commands` to delegate to `cargo generate-lockfile` or `cargo check`.
- Built-in publishing targets `crates.io`; `monochange publish readiness` verifies `publish`, `description`, and `license` / `license-file` (accepting workspace inheritance).
- Optional Rust API compatibility checking is available via `[ecosystems.cargo.semver_checks]` during `monochange change classify --detection-level semantic`.

### npm, pnpm, Yarn, and Bun (`type = "npm"`)

- Covers npm, pnpm (`pnpm-workspace.yaml`), Yarn Classic/Berry, and Bun workspaces plus standalone `package.json`.
- Updates `dependencies`, `devDependencies`, and `peerDependencies` (default prefix `^`); preserves `workspace:` and `link:` protocols.
- Directly updates `package-lock.json`, `pnpm-lock.yaml` (including pnpm 12 two-document lockfiles), `yarn.lock`, `bun.lock`, and `bun.lockb`.
- Built-in publishing targets `npm` with OIDC trusted-publishing diagnostics and provenance enforcement (`attestations.require_registry_provenance = true`).

### Dart and Flutter (`type = "dart"`)

- Canonical ecosystem name is `dart` for both pure Dart and Flutter packages (`flutter` is accepted as an alias and normalized to `dart`).
- Updates `pubspec.yaml` versions and `dependencies`/`dev_dependencies` ranges (default prefix `^`), and directly rewrites `pubspec.lock`.
- `monochange versions sync` converts internal `path:` references to version constraints when `resolution: workspace` is set.
- Built-in publishing targets `pub.dev` (using `flutter pub publish` for Flutter packages). Trusted publishing on `pub.dev` requires a tag ref matching the package's pub.dev tag pattern; see [trusted-publishing.md](trusted-publishing.md).

### Python (`type = "python"`)

- Supports PEP 621 `[project]`, Poetry `[tool.poetry]`, uv workspaces (`[tool.uv.workspace]`), and standalone `pyproject.toml`.
- Default internal dependency prefix is `>=`; preserves extras such as `pkg[cli]`.
- To rewrite a Python package's own `version` field in `pyproject.toml`, configure a typed `versioned_files` entry with `fields = ["version"]`.
- Lockfile behavior is command-based:

<!-- {=pythonLockfileCommandInference} -->

For Python projects, monochange infers package-manager commands instead of mutating lockfiles directly: `uv.lock` uses `uv lock`, and `poetry.lock` uses `poetry lock`. Poetry 2 preserves existing locked versions by default; its removed `--no-update` option must not be added. Unknown Python lockfile names are skipped rather than guessed.

<!-- {/pythonLockfileCommandInference} -->

- Built-in publishing targets PyPI using `uv build --out-dir dist` and `uv publish`.

### Go (`type = "go"`)

- Discovers standalone `go.mod` modules; module versions live in git tags (`v1.2.3` for root modules, `<submodule>/v1.2.3` for submodules).
- Rewrites intra-workspace `require` directives in `go.mod` and infers `go mod tidy` to refresh `go.sum`.
- Set `tag = true` and `initial_version` as a fallback when no matching tag exists yet; verify resolved tag baselines with `monochange preview --format json`.

### GitHub Actions (`type = "github_actions"`)

- Declared explicitly via `[package.<id>]` pointing at a directory containing `action.yml` or `action.yaml`.
- Versions live in git tags; use `floating_tags = ["v{{ major }}.{{ minor }}", "v{{ major }}"]` to move major/minor action aliases automatically on non-prerelease releases.
- If a sibling `package.json` exists, its `version` field is kept in sync automatically.

### Swift (`type = "swift"`)

- Discovers `Package.swift` manifests. Versions live in git tags (`version_source = "tag"` behavior); the git tag and provider release are the publish artifact.

### CocoaPods (`type = "cocoapods"`)

- Discovers `.podspec` and `.podspec.json` manifests, rewrites `s.version`, and supports built-in publishing to `cocoapods_trunk`.

### Gradle (`type = "gradle"`)

- Discovers `gradle.properties` manifests declaring `VERSION_NAME`, updates `VERSION_NAME` (and any configured extra keys), and supports built-in publishing to `maven_central` (Sonatype Central Portal).

### Deprecated: Deno (`type = "deno"`)

- `deno.json` / `deno.jsonc` discovery and `jsr` publishing remain supported with deprecation warnings. Do not configure Deno for new packages.
