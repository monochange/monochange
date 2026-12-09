# Start here

`monochange` is easiest to learn with one safe local walkthrough.

In a few minutes you will:

- install the CLI
- generate a starter `monochange.toml` with `monochange init`
- validate and lint the workspace
- discover package ids
- create one change file
- preview next versions and unified diffs without writing files

> [!TIP]
> This walkthrough is completely non-destructive: nothing is committed, tagged, or published. Run `monochange skill` at any point to list the bundled offline skill modules from the CLI.

## 1. Install the CLI

Install the prebuilt native binary from npm:

```bash
npm install -g @monochange/cli
monochange --help
```

Or install from crates.io:

```bash
cargo install monochange
monochange --help
```

Or run directly with Nix / [devenv](https://devenv.sh/):

```bash
nix run github:ifiokjr/nixpkgs#monochange -- --help
```

## 2. Generate a starter config

Run `monochange init` at the repository root:

```bash
monochange init
```

`monochange init` scans the repository, detects packages across supported ecosystems, and writes an annotated starter `monochange.toml`. Pass `--provider github` (or `gitlab`, `gitea`, `forgejo`) if you also want `[source]` pre-populated from `origin` (GitHub also generates starter workflow files).

## 3. Validate and lint the workspace

```bash
monochange step validate
monochange check
```

`monochange step validate` verifies `monochange.toml` and `.changeset/*.md` targets. `monochange check` adds manifest and changeset lint rules configured under `[lints]` (`--fix` applies safe autofixes).

## 4. Discover package ids

```bash
monochange discover --format json
```

Use the reported package ids in commands and changesets. Whenever you are unsure which id to target, rerun `monochange discover --format json` and copy the id directly.

## 5. Create one change file

```bash
monochange create --package <id> --bump patch --reason "Describe the change"
```

Or launch the interactive wizard with `monochange create -i`.

Most changes should target a leaf package id; use a group id only when the change is intentionally owned by the entire group. A generated changeset file looks like this:

```markdown
---
<id>: patch
---

# Describe the change
```

Add `--type` and `--details` when you want structured changelog routing and richer release notes:

```bash
monochange create \
  --package <id> \
  --bump minor \
  --type feat \
  --reason "Add release preview diffs" \
  --details "Shows unified version and changelog patches during dry runs."
```

## 6. Preview versions and diffs safely

Check next planned versions without writing anything:

```bash
monochange next
```

Preview the full release plan and unified file patches without mutating the workspace:

```bash
monochange preview --diff
```

Pass `--format json` for structured automation output, `--format markdown` for raw Markdown notes, `monochange versions sync --dry-run` to preview internal dependency constraint updates, and `monochange diagnose --format json` to inspect changeset git/PR provenance.

## Package ids first, groups later

A simple mental model:

1. `monochange` discovers packages across your ecosystems.
2. You author explicit changesets against leaf package ids.
3. `monochange` propagates dependent bumps automatically.
4. `[group.<id>]` synchronizes packages that intentionally share one version, tag, and release.

## Troubleshooting

- `monochange init` says `monochange.toml` already exists: keep your config and continue with `monochange step validate`, or pass `--force` to regenerate from scratch.
- `monochange step validate` reports an unknown target: rerun `monochange discover --format json` and copy a declared package or group id.
- Want offline guidance for an AI coding agent? Run `monochange skill` or `monochange skill read <topic>`.

## Next steps

- [Installation](./01-installation.md): npm, Cargo, Nix, GitHub App, and contributor setup
- [Your first release plan](./02-setup.md): fuller walkthrough built around `monochange init`
- [Ecosystems](./ecosystems.md): Cargo, npm/pnpm/Yarn/Bun, Dart/Flutter, Python, Go, Swift, CocoaPods, Gradle, and GitHub Actions
- [Configuration reference](./04-configuration.md): full package, group, changelog, stream, and `[cli.*]` reference
- [Release planning](./06-release-planning.md): changesets, dry runs, diff previews, and planning rules
- [GitHub automation](./08-github-automation.md): provider releases, release PRs, and `monochange/actions`
- [Conditional CI gatekeeper](./17-ci-gatekeeper.md): skip unaffected CI jobs safely with `monochange ci`
- [Subagents and MCP](./09-assistant-setup.md): offline skill, repo-local subagents, and MCP best practices
- [Manifest linting](../reference/linting.md): `monochange check` presets and rules
