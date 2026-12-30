<!-- {=projectGuideLogo} -->

<div class="monochange-guide-logo">
  <img class="monochange-logo-light" src="branding/logo-280.png" alt="monochange" width="280" height="171">
  <img class="monochange-logo-dark" src="branding/logo-dark-280.png" alt="monochange" width="280" height="171">
</div>

<!-- {/projectGuideLogo} -->

# Introduction

<!-- {=projectReadmeOverview} -->

`monochange` is a unified release-planning, manifest-linting, and CI automation toolkit for polyglot monorepos.

It discovers packages across Cargo, npm/pnpm/Yarn/Bun, Dart/Flutter, Python, Go, Swift, CocoaPods, Gradle, and GitHub Actions, normalizes internal dependency edges into one graph, turns explicit `.changeset/*.md` files into deterministic release plans, and drives changelogs, release pull requests, tags, registry publishing, semantic change classification, and conditional CI gating from a single `monochange.toml`.

<!-- {/projectReadmeOverview} -->

This handbook walks from your first safe local dry run through multi-ecosystem configuration, audience-specific release notes, manifest linting, semantic change classification, frozen release cuts, OIDC trusted publishing, conditional CI gating, AI agent / MCP integration, and product feedback components.

## Start with one safe walkthrough

Install the prebuilt CLI from npm (or `cargo install monochange`):

```bash
npm install -g @monochange/cli
monochange --help
```

Then run the core local flow:

<!-- {=projectCoreWorkflow} -->

Generate a starter configuration from the packages `monochange` detects:

```bash
monochange init
```

`monochange init` writes a minimal, annotated `monochange.toml`. Built-in commands such as `monochange create`, `monochange check`, `monochange next`, `monochange preview`, `monochange prepare`, and every `monochange step <name>` work immediately with no `[cli.*]` definitions required. Add `[cli.<name>]` tables (or run `monochange command` interactively) whenever you want repository-specific composite workflows. Pass `init --force` to regenerate the starter configuration from scratch.

For automated CI setup, include `--provider`:

```bash
monochange init --provider github
```

This configures `[source]` from your `origin` remote and creates GitHub Actions workflows for changeset policy and release automation.

Validate the workspace and run manifest/changeset lints:

```bash
monochange step validate
monochange check
```

Discover the package ids and groups used in commands and changesets:

```bash
monochange discover --format json
```

Create a change file for a package id:

```bash
monochange create --package <id> --bump patch --reason "describe the change"
```

Most changes should target a leaf package id; use a group id only when the change is intentionally owned by the entire group.

When a dependent package only changes because an upstream dependency or group moved first, record `caused_by` explicitly in the `.changeset/*.md` frontmatter (or via the `monochange_change` MCP tool):

```markdown
---
dependent-id:
  bump: none
  caused_by: [upstream-id]
---

# Follow up on upstream release
```

Check planned versions and preview unified diffs safely without mutating the workspace:

```bash
monochange next
monochange preview --diff
```

Durable workspace files (package manifests, lockfiles, changelogs, `.changeset/` files, and `.monochange/releases/*/release.json` unless `--release-json` is passed) are left untouched during preview, though single-cohort dry runs may write gitignored `.monochange/local/` caches (`--cohort all --dry-run` writes nothing at all). Nothing is published during preview. When you are ready to update manifests, lockfiles, and changelogs and consume applied changesets locally, run `monochange prepare` (or `monochange run <workflow>` when your repository defines a custom release workflow).

<!-- {/projectCoreWorkflow} -->

For human-readable output, `monochange preview` defaults to concise text; pass `--format markdown` for raw Markdown, `--format json` for automation, and `--diff` for unified file patches. Use `monochange next` when you only want planned package and group versions, and `monochange versions` (read-only) or `monochange versions sync --dry-run` to inspect internal dependency constraints before writing files.

## Recommended reading paths

- **New to `monochange`**: [Start here](./guide/00-start-here.md) → [Installation](./guide/01-installation.md) → [Your first release plan](./guide/02-setup.md) → [Ecosystems](./guide/ecosystems.md)
- **Configuring a polyglot workspace**: [Discovery](./guide/03-discovery.md) → [Configuration reference](./guide/04-configuration.md) → [Version groups](./guide/05-version-groups.md) → [Release planning](./guide/06-release-planning.md)
- **Automating releases and CI**: [GitHub automation](./guide/08-github-automation.md) → [Trusted publishing](./guide/07-trusted-publishing.md) → [Frozen release cuts](./guide/16-frozen-release-cuts.md) → [Release cohorts](./guide/18-release-cohorts.md) → [Staging and production](./guide/19-staging-and-production.md) → [Conditional CI gatekeeper](./guide/17-ci-gatekeeper.md)
- **AI agents and MCP**: [Subagents and MCP](./guide/09-assistant-setup.md) → [Change classification](./reference/change-classification.md) → [CLI snapshot emitters](./reference/cli-snapshot-emitters.md)
- **Product feedback**: [Feedback widget and SDKs](./guide/feedback-widget.md) → [Connected feedback agents](./guide/feedback-connected-agents.md)

## Command and automation matrix

<!-- {=projectCommandAutomationMatrix} -->

Built-in commands such as `discover`, `check`, `create`, `next`, `preview`, `prepare`, `notes`, `affected`, `ci`, `publish`, `skill`, and `mcp` work without `[cli.*]` definitions. Every built-in step is also exposed as `monochange step <name>`. Optional `[cli.<name>]` tables run as `monochange run <name>`.

| Goal                                  | Command                                                                                 | Use it when                                                                                                |
| ------------------------------------- | --------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| Validate config and changesets        | `monochange step validate`                                                              | You edited `monochange.toml`, `.monochange/overrides.toml`, or `.changeset/*.md`                           |
| Lint manifests and changesets         | `monochange check`                                                                      | You want validation plus ecosystem manifest and changeset lint rules (`--fix` applies safe autofixes)      |
| Format configuration                  | `monochange format`                                                                     | You want canonical section, package, group, and workflow ordering in `monochange.toml`                     |
| Inspect package ids and groups        | `monochange discover --format json`                                                     | You need the normalized workspace model and dependency graph                                               |
| Sync internal dependency ranges       | `monochange versions sync --dry-run`                                                    | You want internal dependency references aligned to canonical workspace versions                            |
| Classify API and CLI diffs            | `monochange change classify --detection-level semantic --format json`                   | You want evidence-backed bump proposals comparing the PR against both base and latest release              |
| Create release intent                 | `monochange create --package <id> --bump <severity> --reason "..."`                     | You need a new `.changeset/*.md` file (or pass `-i` for the interactive wizard)                            |
| Audit pending changeset provenance    | `monochange step diagnose-changesets --format json`                                     | You need git provenance, PR/MR links, or linked issues for pending changesets                              |
| Check next versions (read-only)       | `monochange next`                                                                       | You want planned package and group versions from pending changesets without writing files                  |
| Preview release plan and file diffs   | `monochange preview --diff`                                                             | You want full changelog and manifest diffs without mutating the workspace                                  |
| Render one release-note output        | `monochange notes --output <id> [--target <id>]`                                        | You want one configured audience output (Markdown, JSON, or text) without preparing a release              |
| Evaluate PR changeset coverage        | `monochange affected --verify --from origin/main --format json`                         | CI should verify changed packages have matching changesets                                                 |
| Gate conditional CI jobs              | `monochange ci decide --format github-outputs --on-error run-all`                       | CI should skip unaffected jobs safely based on the dependency graph (and optional decision model)          |
| Create a durable release commit       | `monochange step commit-release`                                                        | You want a release commit carrying a durable `ReleaseRecord`                                               |
| Open or update a release request      | `monochange step open-release-request`                                                  | You want a rolling release PR/MR or frozen release cut updated from current release state                  |
| Inspect a past release record         | `monochange step release-record --from <ref>`                                           | You need the durable release declaration from a commit or tag                                              |
| Create post-merge release tags        | `monochange step tag-release --from HEAD`                                               | A release commit landed on the release branch and needs its declared git tags                              |
| Sync published cut bookkeeping        | `monochange step open-sync-request --from HEAD`                                         | A frozen release cut published and needs its release record and changelog synced back to the base branch   |
| Check package publish readiness       | `monochange publish readiness --from HEAD --output .monochange/local/readiness.json`    | You want non-mutating registry and OIDC preflight checks before publishing                                 |
| Bootstrap missing registry packages   | `monochange publish placeholder`                                                        | First-time packages need a `0.0.0` placeholder published before trusted-publishing enrollment              |
| Plan rate-limited publish batches     | `monochange step plan-publish-rate-limits --readiness .monochange/local/readiness.json` | You want dependency-ordered publish batches sized for registry rate limits                                 |
| Publish packages to registries        | `monochange publish packages --output .monochange/local/publish-result.json`            | You want built-in publishing to `crates.io`, `npm`, `pub.dev`, PyPI, Go proxy, CocoaPods, or Maven Central |
| Publish hosted/provider releases      | `monochange step publish-release`                                                       | You want GitHub, GitLab, Gitea, or Forgejo releases created from prepared release state                    |
| Repair a recent release               | `monochange step retarget-release --from <tag> --target <commit>`                       | You need to move a recently created release tag set to a follow-up commit                                  |
| Read offline agent skill or start MCP | `monochange skill` / `monochange mcp`                                                   | An AI agent needs full bundled documentation or structured JSON tools over stdio                           |

<!-- {/projectCommandAutomationMatrix} -->

## What `monochange` can do

<!-- {=projectMilestoneCapabilities} -->

- discover and plan releases across Cargo, npm/pnpm/Yarn/Bun, Dart/Flutter, Python, Go, Swift, CocoaPods, Gradle, and GitHub Actions
- normalize internal dependency edges into one graph and synchronize shared package groups with `[group.<id>]`
- enforce workspace manifest and changeset quality rules with `monochange check` and `--fix`
- classify pull-request and latest-release API/CLI diffs with `monochange change classify` and validate changeset evidence with `monochange changeset validate`
- render audience-specific multi-stream changelogs and release notes in Markdown (`monochange`, `keep_a_changelog`), JSON, and plain text, or preview one artifact with `monochange notes`
- run rolling release PRs or frozen release cuts (`strategy = "cut"`) with prerelease states, branch-level `.monochange/overrides.toml`, and git-embedded `ReleaseRecord` bookkeeping
- gate expensive CI jobs deterministically (and optionally with an AI decision model) via `monochange ci`
- publish packages with non-mutating readiness checks, placeholder bootstrapping, rate-limit batching, and OIDC trusted publishing
- automate verified release commits and cross-repo dispatches through the free monochange GitHub App and `monochange/actions`
- integrate AI coding agents offline through the embedded skill (`monochange skill`), generated repo-local subagents (`monochange subagents`), and the stdio MCP server (`monochange mcp`)

<!-- {/projectMilestoneCapabilities} -->

## What the JSON output includes

Discovery output includes:

<!-- {=projectDiscoveryOutputIncludes} -->

- normalized package records
- dependency edges
- release groups derived from configured groups
- warnings

<!-- {/projectDiscoveryOutputIncludes} -->

Release-plan output includes:

<!-- {=projectReleaseOutputIncludes} -->

- per-package bump decisions
- synchronized group outcomes
- compatibility evidence
- warnings and unresolved items
- optional `fileDiffs` previews when you request `--diff`

<!-- {/projectReleaseOutputIncludes} -->

If you want a step-by-step guided walkthrough, continue to [Start here](./guide/00-start-here.md).
