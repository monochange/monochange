# Repository onboarding checklist

Use this guide when setting up `monochange` in a repository.

## 1. Inventory the workspace

1. Identify all package ecosystems: Cargo, npm/pnpm/Yarn/Bun, Dart/Flutter, Python, Go, Swift, CocoaPods, Gradle, and GitHub Actions. (Deno / `jsr` is deprecated — do not configure it for new packages.)
2. Identify which packages are release-managed vs. private/unmanaged.
3. Decide which packages release independently vs. together in a `[group.<id>]`.
4. Identify lockfiles, generated schemas, or version constants that must refresh during release preparation.
5. Decide whether CI should use rolling release PRs or frozen release cuts (`strategy = "cut"`), and whether `monochange ci` should gate expensive CI jobs.

## 2. Scaffold and inspect

```bash
monochange init
monochange format
monochange step validate
monochange discover --format json
monochange check
```

Pass `--provider github` (or `gitlab`, `gitea`, `forgejo`) to pre-populate `[source]` from `origin` (GitHub also writes starter `.github/workflows/release.yml` and `.github/workflows/changeset-policy.yml`).

Review the generated `monochange.toml` carefully:

- Quote package ids containing punctuation (`[package."@acme/api"]`).
- Review any generated `[group.*]` table — keep independent packages outside a shared group.
- Use `[ecosystems.<name>]` `enabled = false`, `roots`, and `exclude` to narrow discovery, and `[ecosystems.<name>.auto_discover]` `include`/`exclude` to filter automatic registrations (explicit `[package.*]` tables stay registered). Verify resolved ownership with `monochange config --format json`.
- `init` refuses to overwrite an existing `monochange.toml` unless `--force` is passed (which replaces the file rather than merging), and refuses directories with two competing manifests (keep one release owner per directory or author `monochange.toml` explicitly).
- `init` intentionally writes no `[cli.*]` tables: built-in commands (`create`, `check`, `next`, `preview`, `prepare`, `publish`, `affected`, `ci`) work immediately. Add `[cli.<name>]` workflows (or use `monochange command`) only when you want composite team commands.

## 3. Ecosystem-specific setup checks

- **Python**: add a typed `versioned_files` entry with `fields = ["version"]` for each `pyproject.toml` whose own version should be updated.
- **Go / Swift / GitHub Actions**: versions live in git tags. Inspect existing tags with `git tag --list`, preserve the tag prefix via `version_format` (`primary`, `namespaced`, or custom template), and set `initial_version` only as a fallback when no tag exists yet.
- **CLI packages**: register `[package.<id>].cli = { name, snapshot }` and commit the initial baseline with `monochange snapshot --package <id> --save` so change classification tracks CLI surface changes.
- **Gitignore boundary**: ignore only `.monochange/local/`. Keep `.monochange/releases/`, `.monochange/prerelease-state.json`, `.monochange/prerelease-state/`, `.monochange/overrides.toml`, `.monochange/cli-snapshots/`, and `.monochange/ci-memory.json` tracked in git.

## 4. Verify before merging setup

```bash
monochange format --check
monochange step validate
monochange check
monochange versions list --format json
monochange versions sync --dry-run --format json
monochange preview --format json
```

Remember: `monochange step validate` and `monochange check` validate configuration, manifests, and changeset targets, while `monochange preview --format json` also verifies changelog stream consistency and exact planned file writes.

## 5. Design checklist

- Are packages independently versioned or grouped?
- Which release owners create tags, floating tags, or hosted releases?
- Which packages publish via built-in registry workflows (`mode = "builtin"`) vs. external CI (`mode = "external"`) vs. disabled (`enabled = false`)?
- Does the project need separate developer and user-facing changelog streams (`[changelog.streams.*]` and `[changelog.outputs.*]`)?
- Which paths require changesets in pull requests (`[changesets.affected]`)?
- Which lint presets (`changesets/recommended`, `cargo/recommended`, `npm/recommended`, `dart/recommended`) match the workspace?
- Should AI agents use `monochange subagents` or `monochange mcp`?

## Installation

- **npm**: `npm install -g @monochange/cli`
- **Cargo**: `cargo install monochange`
- **Nix / devenv**: `nix run github:ifiokjr/nixpkgs#monochange` (or add `ifiokjr/nixpkgs` to your flake)
