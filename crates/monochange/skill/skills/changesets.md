# Changesets

Changesets are explicit release intent. They tell monochange which package or group should be considered for a version bump and what human-facing release note to render.

A good changeset answers three questions: what public behavior changed, who is affected, and how monochange should version the affected release target. It should not be a raw commit log or a list of touched files.

## Classify before writing a changeset

<!-- {=changesetClassificationGate} -->

Start with semantic classification of the exact PR base and head, using the CLI for any configured CLI snapshots. Read `breaking_changes` when present and use package decisions, findings, and existing changesets on older reports. Use the net PR evidence and its release-relative cap to choose the bump. Investigate uncertain findings and check for behavioral or generated-contract breaks the analyzer may miss.

Rerun after each push and before merging. For a confirmed break against a released contract, require a dedicated breaking changeset with a migration. Declare `major` even before 1.0 under SemVer and let release planning apply the version shift. For a disputed finding, commit a specific explanation with evidence, such as a companion test or a tracked decision note, and obtain written maintainer review of the finding on that exact revision before merging.

<!-- {/changesetClassificationGate} -->

Follow [Choose changeset severity](./change-classification.md) for commands, evidence review, and a copyable template for disputed findings.

## CLI creation

Prefer the repository's configured workflow if `monochange help` lists one, or use the built-in `monochange create` command (equivalent to `monochange step create-change-file`):

```bash
monochange create --package @acme/api --bump minor --type feat --reason "Add webhook delivery filters"
monochange create -i
```

Always run `monochange step validate` after creating or editing changesets. It checks configuration and target resolution but does not check changelog streams; run `monochange preview --format json` before release to catch audience-stream conflicts (see [Audience streams](#audience-streams)).

When using MCP, `monochange_change` accepts the same fields plus `caused_by`. In `.changeset/*.md` frontmatter, `caused_by` is authored with YAML object syntax.

## File shape

The frontmatter keys must be configured package ids or group ids. Quote ids that contain `@`, `/`, dots, or other punctuation so the YAML/TOML-like frontmatter is unambiguous.

Simple package-to-bump syntax:

```md
---
"@acme/api": minor
---

# Add webhook delivery filters

Users can now filter webhook deliveries by event type and delivery status.
```

When using configured changelog types, the type can be the target value when it maps to the desired default bump:

```md
---
"@acme/api": feat
---

# Add webhook delivery filters

Users can now filter webhook deliveries by event type and delivery status.
```

Prefer the inline form. Whenever the bump you want matches the configured type's default bump, write the type as the target value and nothing else. For example, `docs` maps to `bump: none` in a typical config, so a documentation-only change is:

```md
---
"@acme/api": docs
---

# Document the webhook behavior

Explain the retry and delivery semantics in the README.
```

This applies to every configured type: `feat` implies its default bump, `fix` implies its default, `docs` implies `none`, and so on. Use the inline form as the default choice. Object syntax is reserved for cases where the inline form cannot express the intent.

Use object syntax when you need `bump`, `type`, `version`, or `caused_by` together:

```md
---
"@acme/api":
  bump: minor
  type: feat
---

# Add webhook delivery filters

Users can now filter webhook deliveries by event type and delivery status.
```

Multiple targets are allowed when one user-facing change spans packages:

```md
---
"@acme/api":
  bump: patch
  type: fix
"@acme/ui":
  bump: patch
  type: fix
---

# Preserve dashboard filters after retrying requests

Both the API response and the UI retry flow now keep the same filter state.
```

## Audience streams

Every changeset file resolves to exactly one changelog stream. Types without an explicit stream use the built-in `default` stream. Repositories can route types such as `app_feature` to a custom `user` stream in `monochange.toml`.

<!-- {=changesetAudienceRules} -->

Read the stream and type descriptions in `[changelog.streams]` and `[changelog.types]`, then inspect destinations in `[changelog.outputs]` in `monochange.toml` before choosing a type. The type selects the stream. The package id identifies what changed; it does not select the audience. An application can use both developer and product streams.

- Use the default/developer stream for API contracts, deployment, CI, credentials, migrations, and internal maintenance that only developers or operators need to know about. For example, an app's deployment-key validation can use `app: fix` when `fix` belongs to `default`.
- Use a product stream for outcomes people experience while using the app, such as staying signed in after a reload or connecting a repository. For example, `app: website_fix` selects product notes only when that type is configured with `stream = "website"`.
- Write two changesets for the same package when both audiences need an entry. Explain the operational contract in one and the visible outcome in the other. A developer-only change needs no product entry; do not invent a user benefit to fill that stream.

Every target in one changeset file must resolve to the same stream. Within that audience, choose a type whose configured bump matches the release policy. Stream and bump are separate decisions; a native-binary requirement still applies even when the note is developer-facing.

Ensure each intended stream has an output for the package. A package with `changelog = false` has no implicit default output. Check whether a group retains its developer notes; otherwise configure a named developer output. Run `monochange step validate`, preview with `monochange preview --format json`, and inspect each artifact's `output`, `stream`, `owner_id`, and `path`. Render each intended output with `monochange notes --output <id> [--target <id>]`. The preview checks stream consistency; it cannot determine the audience of prose. Review the rendered notes for audience fit.

<!-- {/changesetAudienceRules} -->

When the same implementation needs both developer and user notes, the same app package can appear in two files with different types:

```md
---
app: fix
---

# Preserve decoded preview state in `PreviewController.retry`

The controller now reuses the cached decode result when the request retry path rebuilds its provider state.
```

```md
---
app: app_feature
---

# Make preview retries faster

Previews now recover without repeating completed work, so users return to their artwork sooner after a network interruption.
```

The first file belongs in the default/developer stream and names the affected implementation contract. The second belongs in the user stream and describes only the visible outcome. Do not combine the audiences in one body or duplicate the same prose across both files.

Run `monochange step validate` after authoring to check configuration and target resolution, then run a release preview with `monochange preview --format json` (or `monochange prepare --dry-run --format json`, or `monochange step prepare-release --dry-run --format json`). The preview is what rejects a file whose target types cross streams: it fails with exit 1 and `changeset targets resolve to multiple changelog streams: <streams>; split the changes into one file per stream`. `monochange step validate` and `monochange check` both pass for a mixed-stream file, so never use them as the stream check. Then inspect each changelog object's `output`, `stream`, `owner_id`, and `path`; those fields are the audit trail for where each note will be published.

## Preparing and using stream-specific release notes

Use this sequence whenever a repository has audience streams:

1. Read `[changelog.types]`, `[changelog.streams]`, and `[changelog.outputs]` in `monochange.toml`. The type selects the stream; the output selects the renderer, target, and eventual destination.
2. Choose the intended reader from the actual change, then select a type in that audience's stream with the required release bump. For example, a configured `native` type can require a major/native release while `app_feature` can identify a minor patch-deliverable feature. An app's deployment-only fix can still use a default-stream type.
3. Write one changeset file per audience that needs the change. Keep developer detail in the default stream and user-visible outcomes in the product stream. If both audiences need the change, create two files, even for the same package.
4. Run `monochange step validate` for configuration and target errors, then preview the complete release with `monochange preview --format json` (or `monochange step prepare-release --dry-run --format json`). The preview is the step that rejects a file whose targets cross streams.
5. Render the exact artifact that reviewers or automation need with `monochange notes`.

```bash
# Print the configured user output.
monochange notes --output user

# Select one target when the output names several packages or groups.
monochange notes --output user --target app

# Write a review/deployment artifact without changing release state.
monochange notes --output user --target app --file artifacts/app-release-notes.md

# `-` explicitly selects stdout and is convenient in reusable scripts.
monochange notes --output user --target app --file -
```

`--output` must name the implicit `default` output or a configured `[changelog.outputs.<id>]`. The output configuration owns the stream and format; the command deliberately has no flags that can reroute a changeset to another audience. If an output targets more than one release owner, pass `--target` so the result is one unambiguous artifact.

The command is read-only. It calculates the same prospective versions and release-note content as release preparation, but it does not update manifests, consume changesets, or write configured changelog destinations. With no `--file`, stdout can be redirected normally:

```bash
monochange notes --output user --target app > artifacts/app-release-notes.md
```

Use the resulting artifact for human review, app-store or patch-release notes, CI attachments, or another publishing system. Use `[source.releases].changelog_output` when the same named output should become the hosted GitHub, GitLab, Gitea, or Forgejo release body. Keep `monochange step prepare-release --dry-run --format json` in the audit trail because it shows all output, stream, owner, path, and version identities together.

Use explicit versions only when you need a specific version rather than semver bump calculation:

```md
---
"@acme/api":
  bump: minor
  type: feat
  version: "2.5.0"
---

# Stabilize webhook filter endpoints
```

### Overriding a type's default bump

Object syntax also lets you keep a type while changing its bump. For example, `docs` defaults to `bump: none`, but you might want a docs change to ship a `patch` bump, or a `minor` bump:

```md
---
"@acme/web":
  bump: patch
  type: docs
---

# Document the webhook behavior
```

Overrides like this are possible, but treat them as the exception. Only override a type's default bump when the user explicitly asks for that version behavior; otherwise use the inline form and let the type's default bump stand.

## `caused_by`

Use `caused_by` when a package is affected because another package changed.

```md
---
"@acme/ui":
  bump: none
  type: none
  caused_by: ["@acme/api"]
---

# Rebuild UI package for API dependency metadata

No user-facing UI behavior changed.
```

`caused_by` can reference package ids or group ids. Author it in `.changeset/*.md` YAML object syntax or pass `caused_by: [...]` to the `monochange_change` MCP tool.

Use `caused_by` to explain propagation instead of pretending a dependent package has its own feature or fix. This keeps changelogs honest while still preserving enough metadata for release planning and policy checks.

## Bump rules

- `major`: breaking API, CLI, protocol, data, or user workflow changes.
- `minor`: new user-facing functionality or behavior.
- `patch`: fixes and compatible improvements.
- `none`: documentation, tests, rebuilds, or dependency/context notes with no version impact.

When in doubt, choose the bump based on the user's or integrator's experience, not on implementation size. A one-line removal from a public API is usually `major`; a large internal refactor can be `none` if no published behavior changes.

## Lifecycle rules

Before adding a new changeset:

1. Read existing `.changeset/*.md` files.
2. Decide whether to create, update, merge, or delete.
3. Target package ids unless a configured group is the real release owner.
4. Keep unrelated changes in separate files.
5. Combine packages only when the release note would be the same.
6. Validate with `monochange step validate`, `monochange check`, or `monochange diagnose --format json`, then preview the release plan with `monochange preview` to catch cross-stream files.

Delete or rewrite stale changesets when the code they describe is reverted before release. Merge near-duplicate changesets when several packages changed for the same outward behavior, but keep unrelated features separate even if they touched the same package.
