# Configuration

Repository configuration lives in `monochange.toml`.

## JSON Schema

A JSON Schema for editor support is published with the book at <https://monochange.github.io/monochange/schemas/monochange.schema.json>. That URL is the moving "current" alias for the latest docs. Stable generated copies use public schema-version suffixes, starting with <https://monochange.github.io/monochange/schemas/monochange.v0.1.schema.json>.

Schema-aware TOML editors such as Taplo can opt in with a comment directive at the top of `monochange.toml`:

```text
#:schema https://monochange.github.io/monochange/schemas/monochange.schema.json
```

The same file is also available from GitHub raw content at <https://raw.githubusercontent.com/monochange/monochange/main/docs/src/schemas/monochange.schema.json>. Regenerate committed schema assets with `schema:update` and verify them with `schema:check`; `lint:all` runs the check in CI.

## Shared documentation

This book is maintained with `mdt` so shared content blocks stay synchronized across pages.

- Shared blocks live in `.templates/*.t.md`
- Consumer files include them with `<!-- {=templateName} -->` directives
- Run `mdt update` (or `docs:update` in this repository) after changing any template or consumer block
- Run `mdt check` (or `docs:check`) before opening a PR to verify synchronization

When you edit a template such as `.templates/cli-steps.t.md`, the changes propagate to every documentation file that references it. This keeps the book, readmes, and inline help consistent without manual copying.

## Defaults

<!-- {=configurationDefaultsSnippet} -->

```toml
[defaults]
# Severity added to a dependent package when this package changes.
# `bump_propagation` on a package or group overrides this floor.
parent_bump = "patch"
# Parsed and validated, but discovery reports private packages either way.
include_private = false
# Warn when group members carry different current versions.
warn_on_group_mismatch = true
# Conflicting explicit `version` entries across changesets: warn and pick the
# highest (false, the default) or fail planning outright (true).
strict_version_conflicts = false
# Ecosystem for [package.*] tables that omit `type`.
package_type = "cargo"

[defaults.changelog]
# `{{ path }}` is replaced with each package path.
path = "{{ path }}/changelog.md"
# `keep_a_changelog` or `monochange`.
format = "keep_a_changelog"
```

<!-- {/configurationDefaultsSnippet} -->

## Packages

Declare every release-managed package explicitly.

<!-- {=configurationVersionGroupsSnippet} -->

```toml
[defaults]
package_type = "cargo"

[defaults.changelog]
path = "{{ path }}/changelog.md"
format = "keep_a_changelog"

[package.sdk-core]
path = "crates/sdk_core"
versioned_files = [
	# A bare string infers the package ecosystem (`cargo` here).
	"Cargo.toml",
	# An explicit entry names the ecosystem, and can update another package's
	# manifest when `name` identifies it.
	{ path = "crates/sdk_core/extra.toml", type = "cargo" },
]
# Skip the Git tag for this package.
tag = false
# Skip the provider release for this package.
release = false
# Default tag shape, rendering `sdk-core/v1.2.3`.
version_format = "namespaced"

[package.sdk-core.changelog]
# Override the default changelog path and format for this package only.
path = "crates/sdk_core/CHANGELOG.md"
format = "monochange"
```

<!-- {/configurationVersionGroupsSnippet} -->

## Bump propagation to dependents

<!-- {=configurationBumpPropagationSnippet} -->

Packages, groups, and the `defaults` section declare what a target's own changes mean for the packages that depend on them via `bump_propagation`:

```toml
[defaults]
# Workspace-wide fallback for dependents with no package or group declaration.
bump_propagation = "inherit"
bump_propagation_max = "major"

[package.core]
# Dependents match this package's release severity, never exceeding `minor`.
bump_propagation = "inherit"
bump_propagation_max = "minor"

[package.tooling]
# Dependents always receive at least a minor bump from this package's changes.
bump_propagation = "minor"

[package.leaf]
# Dependents never release because of this package.
bump_propagation = "none"

[group.sdk]
# A group declaration applies to members that declare nothing.
packages = ["core"]
bump_propagation = "major"
```

- `inherit` matches the target's own release severity: a breaking change in the package means breaking changes for its dependents. `bump_propagation_max` clamps the inherited severity (only valid with `inherit`).
- A fixed severity (`none`, `patch`, `minor`, `major`) is a floor: dependents release at least that severity whenever the package releases. `none` disables dependency propagation entirely.
- Declarations resolve most-specific-first: a package declaration overrides its group's declaration, which overrides `[defaults].bump_propagation`. Targets matching no declaration fall back to the `[defaults].parent_bump` floor. Semantic compatibility evidence can still escalate beyond the declared floor.

<!-- {/configurationBumpPropagationSnippet} -->

Required fields:

- `path`
- `type`, unless `[defaults].package_type` is set

Supported `type` values:

- `cargo`
- `npm`
- `dart`
- `flutter`
- `python`

Optional package fields:

- `type`, when `[defaults].package_type` is set
- `bump_ceiling`
- `changelog`
- `classification_enforced`
- `empty_update_message`
- `publish`
- `versioned_files`
- `tag`
- `release`
- `version_format`

`version_format` controls the Git tag identity used for package and group releases. It defaults to `namespaced` when no configuration is set, which produces collision-safe tags like `my-package/v1.2.3`. Set it to `primary` for the single top-level release identity that should use tags like `v1.2.3`. You can also provide a custom tag template with `{{ name }}`, `{{ version }}`, and `{{ ecosystem }}`:

```toml
[package.cli]
path = "crates/cli"
type = "cargo"
version_format = "{{ ecosystem }}/{{ name }}/v{{ version }}"
```

Custom formats must include `{{ version }}`, render to valid Git tag names without whitespace or other invalid ref characters, and must not collide with another release owner for the same sample version. If several packages share a custom format, include `{{ name }}` so the generated tags remain unique.

`version_source` controls where release planning reads the package's current release version from. The default `manifest` reads the version field from the package manifest. Set `version_source = "tag"` when the manifest carries no version, such as GitHub Actions repositories, or when the tag is the release identity:

<!-- {=tagBaselinePolicy} -->

Tag baselines use the highest semantic version among repository tags that match the release owner's `version_format`. Selection does not require the tag's commit to be reachable from the current branch.

<!-- {/tagBaselinePolicy} -->

```toml
[package.web]
path = "."
type = "npm"
version_source = "tag"
initial_version = "0.1.0"
```

`initial_version` is the baseline used when no matching release tag exists yet; without it, a tag-versioned package with no tag produces a warning and no release target.

`floating_tags` declares moving tag aliases that `tag-release` force-moves to every non-prerelease release tag, such as `v1.2`, `v1`, or `latest`:

```toml
[package.cli]
path = "crates/cli"
type = "cargo"
version_format = "primary"
floating_tags = ["v{{ major }}.{{ minor }}", "v{{ major }}"]
```

Alias templates support `{{ major }}`, `{{ minor }}`, `{{ patch }}`, and the `version_format` variables (`{{ version }}`, `{{ name }}`, `{{ ecosystem }}`). Floating tags are skipped for prereleases, never receive provider releases, and are excluded from baseline and previous-tag resolution.

### Classification policy

`bump_ceiling` and `classification_enforced` decouple change classification from what a package is allowed to release.

- `bump_ceiling` caps the severity classification may propose for the package. It clamps the proposed changeset bump, the enforceable minimum, and the release floor to the ceiling, and never raises a smaller bump.
- `classification_enforced = false` makes classification advisory for the package. The proposal still appears in reports and change-classification comments, but `monochange changeset validate --api` never fails on its behalf.

Both fields resolve most-specific-first: a package declaration overrides its group's declaration, and a group declaration applies to members that do not declare their own. Set the policy on a group when a whole family of packages shares it.

```toml
[group.main]
packages = ["cli", "docs-site"]

[package.docs-site]
path = "packages/docs-site"
type = "npm"
# Prose-only package: keep the advisory proposal at patch and never block a
# release on classification.
bump_ceiling = "patch"
classification_enforced = false
```

`changelog` accepts three forms on packages:

- `true` → use `{{ path }}/CHANGELOG.md`
- `false` → disable the package changelog
- `"some/path.md"` → use that exact path

`[defaults].changelog` also accepts three forms:

- `true` → default every package to `{{ path }}/CHANGELOG.md`
- `false` → default every package to no changelog
- `"{{ path }}/changelog.md"` or another pattern → replace `{path}` with each package path

A package-level `changelog` value overrides the default for that package.

The table form also accepts `initial_header`. monochange renders this Markdown only when a changelog file is created from empty content. Existing changelog preambles are preserved and are not rewritten on later releases. If `initial_header` is omitted or blank, monochange uses the selected format's built-in header: `keep_a_changelog` gets the Keep a Changelog/SemVer preamble, and `monochange` gets the monochange-managed preamble. Package and group changelog tables can override the default header.

```toml
[defaults.changelog]
path = "{{ path }}/changelog.md"
format = "keep_a_changelog"
initial_header = """
# Changelog

All notable changes to this project will be documented in this file.

This changelog is managed by [monochange](https://github.com/monochange/monochange).
"""
```

`initial_header` templates can use release context such as `{{ monochange_version }}`, `{{ config_path }}`, `{{ monochange_config_path }}`, `{{ workspace_root }}`, `{{ changelog_path }}`, `{{ changelog_format }}`, `{{ package }}`, `{{ package_name }}`, `{{ package_id }}`, `{{ package_path }}`, `{{ group }}`, `{{ group_name }}`, `{{ group_id }}`, `{{ member_count }}`, `{{ members }}`, `{{ release_owner }}`, `{{ release_owner_kind }}`, `{{ version }}`, `{{ new_version }}`, and `{{ current_version }}`.

`empty_update_message` lets changelog targets render a readable fallback entry when a version update is required but no direct release notes were recorded for that target. This is especially useful for grouped packages that keep their own changelog entries even when only another member of the group changed.

`empty_update_message` can be set on:

- `[defaults]`
- `[package.<id>]`
- `[group.<id>]`

Per-package changelog overrides (`[package.<id>.changelog]`) can also customize sections:

- `[defaults]`
- `[package.<id>]`
- `[group.<id>]`

Defaults are inherited by packages and groups; package/group definitions append target-specific sections on top of the workspace defaults.

Template placeholders may include:

- `{{ package }}` / `{{ package_name }}`
- `{{ package_id }}`
- `{{ group }}` / `{{ group_name }}`
- `{{ group_id }}`
- `{{ version }}` / `{{ new_version }}`
- `{{ current_version }}` / `{{ previous_version }}`
- `{{ bump }}`
- `{{ trigger }}`
- `{{ ecosystem }}`
- `{{ release_owner }}` / `{{ release_owner_kind }}`
- `{{ members }}` / `{{ member_count }}` for group changelogs
- `{{ reasons }}`

Fallback order:

- package changelog entries: package → group → defaults → built-in message
- group changelog entries: group → defaults → built-in message

The built-in grouped-package fallback reads:

> No package-specific changes were recorded; `{{ package }}` was updated to {{ version }} as part of group `{{ group }}`.

## Prerelease mode

Enable `[prerelease]` when you want repeatable alpha/rc/binary prerelease builds before the final stable release. Prerelease mode writes SemVer prerelease versions into manifests by default, keeps changesets for the later stable release, skips changelog file updates by default, and does not publish packages unless explicitly enabled.

```toml
[prerelease]
enabled = true
channel = "alpha"
numbering = "increment" # increment | date | datetime
start_number = 0 # first numeric counter for `numbering = "increment"` (e.g. 0 -> alpha.0, 1 -> rc.1)
base = "planned" # planned | current-stable | fixed
base_version = "0.0.0" # required when base = "fixed"
branches = [
	"next",
	"prerelease/*",
] # optional; overrides [source.releases].branches for tag/publish checks while enabled

write_manifests = true
keep_changesets = true
changelog = false
release_notes = true
publish_packages = false
```

Base strategies:

- `planned`: compute the next stable version from changesets and dependency propagation, then append the prerelease suffix.
- `current-stable`: use the current/original stable manifest version as the prerelease base.
- `fixed`: use `base_version`, which is useful for binary/nightly workflows such as `0.0.0-alpha.0`.

When no changesets exist, workspace-wide prerelease mode still synthesizes release decisions from discovered packages and version groups. Repeated prerelease runs persist state in `.monochange/prerelease-state.json` so a series advances from `alpha.0` to `alpha.1` (or `rc.1` to `rc.2` when `start_number = 1`) without repeatedly reapplying the same stable bump. Set `branches` when prerelease tag/publish workflow steps should be allowed from a different branch set than stable releases. Disable prerelease mode for the final stable release; successful stable preparation removes the state file (or removes only the graduated target's entry when other targets stay in prerelease mode). If prerelease mode is disabled for every target and `.monochange/prerelease-state.json` is still present, validation/check fails so stale prerelease state is not ignored. With [release cohorts](#release-cohorts), each named cohort keeps its own state file.

### Per-package, per-group, and branch-level overrides (`.monochange/overrides.toml`)

You can enable prerelease mode selectively for individual packages or version groups while keeping the rest of the workspace in normal stable mode.

Overrides can be written inline in `monochange.toml` under `[package.<id>]` or `[group.<id>]`, or placed on a branch in `.monochange/overrides.toml` so `monochange.toml` stays untouched across branches. `.monochange/overrides.toml` is validated against the published `overrides.schema.json` contract:

```toml
#:schema https://monochange.github.io/monochange/schemas/overrides.schema.json

# Optional shared prerelease defaults for targets enabled below.
# Omitting `enabled` here leaves workspace-wide prerelease mode off.
[prerelease]
start_number = 1
branches = ["next"]

# Short forms: `true`, `false`, or a channel string such as `"rc"`.
[package.experimental]
prerelease = "rc"

# Full table form for fine-grained per-target control:
[package.core.prerelease]
channel = "rc"
start_number = 1
publish_packages = true

# Put an entire group into prerelease mode while opting one member back out:
[group.sdk]
prerelease = "beta"

[package.stable_helper]
prerelease = false
```

Resolution precedence from lowest to highest is:

1. `monochange.toml` `[prerelease]`
2. `.monochange/overrides.toml` `[prerelease]`
3. `monochange.toml` `[group.<id>].prerelease`
4. `.monochange/overrides.toml` `[group.<id>].prerelease`
5. `monochange.toml` `[package.<id>].prerelease`
6. `.monochange/overrides.toml` `[package.<id>].prerelease`

Key behaviors in mixed workspaces:

- **Group detachment and rejoining**: when a member of `[group.<id>]` resolves to a different prerelease lane than its group (for example, the group is stable while one member uses `prerelease = "rc"`), monochange detaches that member from lockstep group planning. It receives its own prerelease version, tag, and hosted release notes while the remaining group members continue releasing stably together. Removing the override graduates the package and rejoins it with its group.
- **Never-released packages**: packages starting at `0.0.0`, `0.1.0`, `0.1.0-alpha.0`, or tag-versioned packages without an existing tag can incubate in prerelease mode independently (including inside an already-mature version group) and graduate to their first stable release when ready.
- **Mixed dependency isolation**: stable dependents are never bumped or rewritten onto a prerelease dependency version (monochange emits a warning instead), while prerelease dependents still update when stable or prerelease dependencies release.
- **Partial changeset settlement**: when a changeset targets both stable and prerelease owners, stable targets are consumed while pending prerelease targets remain in the changeset file until those packages graduate.
- **Hosted releases and npm dist-tags**: GitHub, Gitea, and Forgejo mark `prerelease = true` per release target based on whether each target's version is a SemVer prerelease, leaving stable targets in the same manifest as stable releases. For npm and pnpm publishing, SemVer prerelease versions automatically pass `--tag <channel>` (or `--tag next` for numeric-only prereleases) so prereleases never overwrite npm's `latest` dist-tag.

### Prerelease release notes

`release_notes = true` (the default) renders hosted release notes for each prerelease even though `changelog = false` skips changelog _file_ updates. Notes come from the same configured `[changelog.outputs]` artifacts that stable releases use, so `[source.releases].changelog_output` selects the prerelease body too. For a detached group member that relies on its group's changelog rather than declaring its own package changelog file, monochange synthesizes hosted release notes for the detached target without writing a package changelog file to disk.

Because `keep_changesets = true` leaves earlier changeset files in place, each prerelease reports only the changesets that were **added since the previous prerelease**. A changeset already covered by an earlier prerelease in the same series is omitted from later notes, and editing the body of an already reported changeset does not make it reappear. The already reported changesets are tracked in `.monochange/prerelease-state.json` under `release_note_changesets`.

Two situations restart the series and present every pending change again:

- Changing `channel`, so the first `beta` prerelease does not look like an empty delta after a series of `alpha` prereleases.
- Removing `.monochange/prerelease-state.json` (or a cohort's `.monochange/prerelease-state/<cohort>.json`), which makes the next prerelease the first of a new series.

`keep_changesets = false` consumes the changesets instead, so the delta is naturally empty after the first prerelease and `release_notes` has nothing left to report.

### Prerelease versions and floating tags

A prerelease version never moves a `floating_tags` alias. Aliases such as `v1` or `latest` keep pointing at the newest stable release commit while a prerelease series is active, and only a stable release repoints them. In mixed releases, stable targets move their floating tags normally while prerelease targets skip them.

Switching `channel` also restarts the increment sequence. With `numbering = "increment"`, a series at `1.1.0-alpha.4` becomes `1.1.0-beta.0` (or `1.1.0-beta.1` when `start_number = 1`) after switching to `beta` rather than continuing at `beta.5`.

## Rust semantic compatibility

Rust packages can opt into cargo-semver-checks when `change classify` runs at the semantic detection level:

```toml
[ecosystems.cargo.semver_checks]
enabled = true
timeout_seconds = 300

[[ecosystems.cargo.semver_checks.matrix]]
name = "default"
feature_mode = "default"

[[ecosystems.cargo.semver_checks.matrix]]
name = "all-features"
feature_mode = "all"

[[ecosystems.cargo.semver_checks.matrix]]
name = "linux-no-defaults"
feature_mode = "none"
features = ["server"]
target = "x86_64-unknown-linux-gnu"
```

Each matrix cell defines one supported feature and compilation-target contract. Feature mode accepts `default`, `all`, `none`, or `heuristic`. `features` applies to both endpoints; `baseline_features` and `current_features` support intentional feature renames and migrations. Cell names must be unique. A matrix has 1–16 cells, and `timeout_seconds` is 1–1800 seconds per cell.

Install cargo-semver-checks and every configured Rust target before classification. The analyzer reports failures as incomplete evidence and retains monochange's conservative syntax result. It never silently treats a missing tool or failed target build as compatible.

```bash
cargo install cargo-semver-checks --locked
rustup target add x86_64-unknown-linux-gnu
monochange change classify --detection-level semantic --format json
```

cargo-semver-checks executes Cargo builds, including build scripts and procedural macros, from both comparison endpoints. Use least-privilege CI credentials and do not run this analysis for untrusted pull-request code through `pull_request_target`.

## Package publishing

Built-in package publishing is configured through `publish` on packages and ecosystems.

```toml
[ecosystems.npm.publish]
enabled = true
mode = "builtin"
registry = "npm"
trusted_publishing = true

[ecosystems.npm.publish_order]
dependency_fields = ["dependencies", "devDependencies", "peerDependencies", "catalogDependencies"]

[ecosystems.npm.publish.trusted_publishing]
workflow = "publish.yml"
environment = "publisher"

[ecosystems.npm.publish.attestations]
require_registry_provenance = true

[package.web.publish]
mode = "builtin"
flow = "staged"

[package.web.publish.placeholder]
readme_file = "docs/web-placeholder.md"

[package.legacy.publish]
trusted_publishing = false
```

Supported fields:

- `enabled` - include this package in managed publishing
- `mode` - `builtin` or `external`. When `builtin` (the default), monochange's built-in publisher handles release publishing. When `external`, monochange skips the package during release publishing (`PublishPackages`): your own CI or scripts handle release publishing instead. The `mode` setting does **not** affect placeholder publishing (`PlaceholderPublish`), which processes all packages with `publish.enabled = true`.
- `registry` - public registry override for the package ecosystem
- `flow` - npm-only release flow: `direct` (the default) runs `npm publish` so the version is installable immediately, or `staged` runs `npm stage publish` so the version waits in the npm staging queue until a maintainer approves it with 2FA. Requires npm CLI 11.15+ (pnpm workspaces stage through `pnpm stage publish`). Placeholder publishing always stays direct, and other ecosystems reject the override. See [Trusted publishing](07-trusted-publishing.md) for how staged publishing composes with trusted publishing.
- `trusted_publishing` - `true`/`false` or a table with `enabled`, `repository`, `workflow`, and `environment`
- `attestations.require_registry_provenance` - require registry-native package provenance when the selected registry/provider capability supports it
- `rate_limits.enforce` - block built-in publish runs when the selected package set exceeds a known single registry window
- `fail_on_duplicate` - fail the publish step when a version is already published on the registry instead of skipping it (default: `false`); the built-in `publish-packages` step exposes the same policy as the `--fail-on-duplicate` CLI input for a single run
- `timeout.timeout_seconds` - maximum seconds a single package publish command may run before it is killed and retried; set to `0` to disable the timeout (default: `300`)
- `timeout.retries` - number of times to retry a publish command that times out before reporting the package as failed (default: `2`)
- `placeholder.readme` - inline placeholder README content
- `publish_order.dependency_fields` - ecosystem-level dependency fields used to topologically order package publishes
- `placeholder.readme_file` - workspace-relative file to use as placeholder README content

Inheritance flows from `[ecosystems.<name>.publish]` to matching packages, and package-level values override the inherited ecosystem defaults. Configure shared trusted-publishing, attestation, and context policy on the ecosystem, then use package-level publish settings for opt-outs or package-specific workflows.

Built-in publishing targets only the canonical public registry for each supported ecosystem:

- Cargo → `crates.io`
- npm packages → `npm`
- Dart / Flutter packages → `pub.dev`
- Python packages → `pypi`
- Go modules → `go_proxy` via VCS tags

Private registries and custom publication flows are still external. For those packages, set `mode = "external"` and handle release publication outside monochange. Placeholder publishing (`monochange publish placeholder`) still works for external-mode packages because it is a bootstrap utility, not a release publishing step.

### Placeholder publishing

`monochange publish placeholder` exists for the bootstrap case where a package must already exist in the registry before you can finish automation setup such as trusted publishing.

Placeholder publishing works for all packages with `publish.enabled = true`, including those set to `publish.mode = "external"`. The `mode` field controls who handles **release** publishing (monochange's built-in publisher vs your own CI/scripts); it does not affect placeholder publishing because that is a one-time bootstrap utility, not a release step. To opt out of placeholder publishing entirely, set `publish.enabled = false`.

For each publishable package, monochange:

- checks whether the package already exists in its configured public registry
- skips packages that already exist
- publishes a placeholder package only for packages that are missing
- uses version `0.0.0`
- renders a default placeholder README unless `placeholder.readme` or `placeholder.readme_file` overrides it

`placeholder.readme` and `placeholder.readme_file` are mutually exclusive. If both are set, config validation fails.

### Publish order dependency fields

`publish_order.dependency_fields` controls which manifest dependency fields create publish-order edges for an ecosystem. npm defaults to `dependencies` and `devDependencies`, so peer packages do not block publishing unless opted in. Cargo defaults stay `dependencies`, `dev-dependencies`, and `build-dependencies`. Dart/Flutter default to `dependencies` and `dev_dependencies`, Python defaults to `dependencies`, and Go defaults to `require`. Optional Python extras (`optional-dependencies`) and Poetry groups (`group.dependencies`) only affect publish order when you opt in.

```toml
[ecosystems.npm.publish_order]
# Add peer and custom package.json fields.
dependency_fields = ["dependencies", "devDependencies", "peerDependencies", "catalogDependencies"]
```

```toml
[ecosystems.npm.publish_order]
# Or remove devDependencies from publish ordering.
dependency_fields = ["dependencies"]
```

```toml
[ecosystems.python.publish_order]
# Include optional dependency groups in Python publish ordering.
dependency_fields = ["dependencies", "optional-dependencies", "group.dependencies"]
```

```toml
[ecosystems.go.publish_order]
# An empty list disables Go require-based publish ordering.
dependency_fields = []
```

The same resolved policy is used by `monochange step plan-publish-rate-limits` and `monochange publish packages`.

### Trusted publishing

`trusted_publishing` lets you tell monochange that package publication is expected to come from a verified GitHub Actions context.

```toml
[ecosystems.npm.publish]
trusted_publishing = true

[ecosystems.npm.publish.trusted_publishing]
repository = "owner/repo"
workflow = "publish.yml"
environment = "publisher"

[package.cli.publish.trusted_publishing]
workflow = "publish-cli.yml"

[package.legacy.publish]
trusted_publishing = false
```

When `trusted_publishing` is enabled:

- npm package publishing must run from a verifiable CI/OIDC identity and must not use long-lived npm token environment variables
- npm trusted-publisher enrollment is manual or external: monochange can render the expected `npm trust github ...` repair command and verify the GitHub workflow context, but `monochange publish packages` does not run `npm trust` automatically
- pnpm workspaces publish with `pnpm publish` (pnpm 11.1.3 or later is required for trusted publishing) so `workspace:` ranges are rewritten on publish; other npm-family workspaces publish with the `npm` CLI
- Cargo, `pub.dev`, and `PyPI` also require manual trusted-publishing setup; monochange reports the setup URL and blocks built-in release publishing until trust is configured

### Attestation policy

`publish.attestations.require_registry_provenance` is separate from `publish.trusted_publishing`. Trusted publishing must be enabled first, then the attestation policy tells monochange to require registry-native package provenance where the selected registry and CI provider support it.

```toml
[ecosystems.npm.publish]
trusted_publishing = true

[ecosystems.npm.publish.attestations]
require_registry_provenance = true

[package.legacy.publish.attestations]
require_registry_provenance = false
```

monochange treats npm provenance as enforceable built-in registry provenance. `PyPI` PEP 740 attestations are modeled in the capability matrix, but `require_registry_provenance` is rejected for `PyPI` until the built-in Python publisher exposes a publish command that can require uploading those attestations. `crates.io`, `pub.dev`, Go proxy publishing, and custom registries are also rejected when this requirement is enabled because monochange cannot verify equivalent registry-native package attestations for those flows.

GitHub release asset attestations are a separate release policy under `[source.releases.attestations]` and are valid only for the GitHub source provider:

```toml
[source.releases.attestations]
require_github_artifact_attestations = true
```

For a GitHub-focused setup guide with exact registry fields, commands, and workflow requirements, see [Trusted publishing and OIDC](./07-trusted-publishing.md). For monorepo workflow and tag-shape recommendations, see [Multi-package publishing patterns](./14-multi-package-publishing.md).

monochange resolves the GitHub trust context from:

- explicit `repository`, `workflow`, and `environment` values in config
- otherwise `[source]` plus GitHub Actions environment such as `GITHUB_WORKFLOW_REF` and `GITHUB_JOB`
- and, when possible, the workflow job environment declared in `.github/workflows/<file>.yml`

If monochange cannot determine the GitHub repository or workflow for an npm package, it cannot render a precise `npm trust github ...` repair command or verify the expected GitHub context.

### Implementation limits

The built-in package publishing flow is intentionally narrow:

- no private or custom registry support in `mode = "builtin"`
- rate-limit planning can batch work and enforce single-window safety, but monochange still does not sleep across windows or requeue later batches automatically
- registry-side trusted-publisher enrollment is still manual for every registry; npm is special only because monochange can render and verify the GitHub setup context

If your workflow needs any of these, keep the package on `mode = "external"` and let your own CI or scripts own publication.

For end-to-end GitHub and GitLab examples - including npm trusted publishing on GitHub and token/external-mode patterns on GitLab - see [Advanced: CI, package publishing, and release PR flows](./13-ci-and-publishing.md).

## Groups

Groups own outward release identity for their member packages.

```toml
[group.sdk]
packages = ["sdk-core", "web-sdk", "mobile-sdk"]
changelog = "changelog.md"
versioned_files = [{ path = "group.toml", type = "cargo" }]
tag = true
release = true
version_format = "primary"
```

Rules:

- group members must already be declared under `[package.<id>]`
- package and group ids share one namespace
- a package may belong to only one group
- only one package or group may use `version_format = "primary"`
- custom `version_format` templates must include `{{ version }}` and render unique, valid Git tag names; include `{{ name }}` when sharing a template across release owners
- group `tag`, `release`, and `version_format` override member package release identity
- package changelogs and package `versioned_files` still apply when grouped
- grouped packages can customize fallback changelog entries with `empty_update_message` when no direct package notes are present
- `[group.<id>.changelog].include` can filter which member-targeted changesets appear in the group changelog without changing release planning or package changelogs

For grouped changelog filtering, use the changelog table form:

```toml
[group.sdk.changelog]
path = "docs/sdk-changelog.md"
include = ["sdk-cli"]
```

`include` accepts:

- `"all"` - include direct group-targeted changesets and all member-targeted changesets (default)
- `"group-only"` - include only direct group-targeted changesets
- `[]` or `["package-id", ...]` - include direct group-targeted changesets plus member-targeted changesets only when every target in that group is listed

## Release cohorts

<!-- {=configurationReleaseCohortsSnippet} -->

Use release cohorts to give parts of one repository independent release tracks. The [release cohorts guide](https://monochange.dev/book/guide/18-release-cohorts) walks through a complete setup; this section is the reference. Each `[cohort.<id>]` table lists the packages and groups that release together, with their own pending changesets, versions, and release pull request. Workspaces without these tables are unaffected.

### Set up independent release pull requests

This example gives a backend, a frontend, and an SDK group separate release pull requests. The workspace already declares `[source]` and the packages `server`, `web`, `sdk-js`, `sdk-react`, and `docs`:

```toml
[group.sdk]
packages = ["sdk-js", "sdk-react"]
version_format = "primary"

[cohort.backend]
members = ["server"]

[cohort.frontend]
members = ["web"]

[cohort.sdk]
members = ["sdk"] # the group id, not its packages
```

No cohort lists `docs`, so it stays in the built-in `default` cohort, which keeps its own release pull request. Do not declare `[cohort.default]`.

These tables are the whole setup:

- **Pull request settings are inherited** from `[source.pull_requests]`, and `strategy` is already `"rolling"` by default. Branches, titles, and labels are made distinct for you. Add `[cohort.<id>.pull_requests]` only for a value that must differ, such as `title` or `labels`. `enabled`, `base`, `branch_prefix`, and `sync` always apply to the whole repository.
- **GitHub's `Latest` badge** follows the cohort that holds the `version_format = "primary"` owner, here `sdk`, or `default` when there is none. Set `latest = true` on at most one cohort, and only to move the badge. `latest = false` opts a cohort out.
- **Each changeset file targets one cohort.** When you select packages from several cohorts, `monochange create` writes one file for each. Split an existing mixed file yourself: keep every bump, and give each file only the details about its own packages.

### Freeze the releases of a busy cohort

A cohort whose release pull request goes stale before CI finishes can use [frozen release cuts](https://monochange.dev/book/guide/16-frozen-release-cuts) while the others stay rolling. This freezes only the backend's releases:

```toml
[cohort.backend.pull_requests]
strategy = "cut"

[source.releases]
branches = ["main", "release/*"] # cuts are tagged and published from release/*
```

`release/*` in `monochange.toml` also covers `release/backend/v1.2.0`. In a GitHub Actions `branches` filter, `*` stops at a slash, so write `release/**` there.

- **Each cohort has at most one open cut**, from `<branch_prefix>/backend/<cut_id>` into the frozen `release/backend/<cut_id>`. Status banners and `/refresh` concern only that cohort.
- **`strategy = "cut"` in `[source.pull_requests]`** also applies to `default` and to every cohort that does not set its own `strategy`. Set `"rolling"` on the cohorts that should not cut.
- **Custom branches need `{{ cohort }}`.** When more than one cohort cuts, validation rejects a `branch_template` without it, because two cohorts can release the same version.
- **Start every release job from a clean checkout of the base branch.** monochange refuses to commit one cohort's release on another cohort's release branch.
- **When you move a cohort from rolling to cut,** merge or close its release pull request and delete the `<branch_prefix>/<cohort>` branch first. Git cannot store that branch next to `<branch_prefix>/<cohort>/<cut_id>`.

### Check ownership and preview each cohort

Formatting is optional and rewrites the whole `monochange.toml`. If your task allows that, do it before the checks. Run `monochange format` to sort cohort tables and members, then `monochange format --check` to verify.

After your last edit, run the checks in this order:

```bash
monochange step validate
monochange cohorts list
monochange preview --cohort all --format json
```

If you edit anything after that, even with `monochange format`, the results are out of date: run `validate`, `cohorts list`, and every preview again. Start with `validate`, because `cohorts list` also prints some setups that validation rejects. `monochange step validate` has no `--format` option; the other two accept `--format json`. The list shows the members, pending changesets, release branch, policy, and `latest` of each cohort. The preview prints one `{cohort, plan}` entry per cohort.

If a dependency blocks one cohort, `--cohort all` fails without printing any plan. The error names the blocked cohort and the dependency. Preview each cohort that `monochange cohorts list` shows as pending, including `default`. Skip the others, because a single-cohort preview fails when nothing is pending:

```bash
monochange preview --cohort backend --format json
monochange preview --cohort sdk --format json
monochange preview --cohort default --format json
```

Previews never change manifests, changelogs, changesets, or release records (unless you pass `--release-json`). `--cohort all` writes nothing. A single-cohort preview can write caches to `.monochange/local/`, which is ignored, so leave them there. Never delete `.monochange/` to clean up, because it can hold committed release records and prerelease state. Always pass `--cohort`: `monochange preview` stops without it, and `monochange next` shows only the `default` cohort.

| Question                                          | Command                                      |
| ------------------------------------------------- | -------------------------------------------- |
| Which cohorts have changesets waiting to release? | `monochange cohorts list`                    |
| Which cohorts need a new release job since a ref? | `monochange cohorts affected --since "$REF"` |

The answers differ. A cohort with older changesets is pending but not affected. A cohort that just lost its last changeset is affected but has nothing pending, and its job closes the release pull request.

### Choose what happens to dependents in other cohorts

Set `cross_cohort_bumps` on the cohort that **depends on** another cohort's packages. For example, if `sdk-js` depends on `server`, this stops a backend release that would also bump the SDK:

```toml
[cohort.sdk]
members = ["sdk"]
cross_cohort_bumps = "error"
```

While a backend change is pending, the `backend` preview then fails by design, and `sdk` can still release. To release both together, put them in one cohort instead. Omit the key to use `"handoff"`:

<!-- {/configurationReleaseCohortsSnippet} -->

<!-- {=releaseCohortBumpPolicies} -->

| Policy                | When a dependency in another cohort is released                                                                                                                                                              |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `"handoff"` (default) | Adds a `.changeset/handoff-<hash>.md` patch changeset for the dependent packages, and updates their dependency constraints when those exclude the new version. The `default` cohort always uses this policy. |
| `"ignore"`            | Leaves the cohort alone, and warns when one of its dependency constraints excludes the new version.                                                                                                          |
| `"error"`             | Stops the other cohort's release before anything is written, and names each blocked dependency.                                                                                                              |

<!-- {/releaseCohortBumpPolicies} -->

<!-- {=configurationReleaseCohortsDetails} -->

A handoff never releases the dependent package itself: the package keeps its version, and its own pending changesets stay in place. For example, when `sdk` depends on `api-types`, releasing `api-types` 2.0.0 adds this file, which the `sdk` cohort's next release consumes like any other changeset:

```markdown
---
sdk:
  bump: patch
  caused_by: ["api-types"]
---

# Updated `api-types` to 2.0.0
```

- Edit the generated changeset if the dependent package needs a larger bump or a better note. Describe the package's own changes in a separate changeset, so that they also reach its dependents when cohorts depend on each other.
- Each released package normally adds one changeset per dependent cohort. Preparing the same release again produces the same file names.
- Cohorts can depend on each other in a cycle, for example through development dependencies. `caused_by` then also lists the earlier releases, and a bump is never handed back to a package or group that caused it. A new change in any of the cohorts still goes around once. If separate causes led to one release, each cause gets its own changeset.
- The release record lists the generated files under `handoff_changesets`.
- If the releasing cohort uses `strategy = "cut"`, the file and the new version reach the base branch together, when the sync pull request is merged. Until then the dependent package releases without them, and keeps the constraint it has. `monochange cohorts list` shows the files that wait.
- Each constraint is checked on its own. If a package lists the same dependency for production and development, only the ranges that exclude the new version change.
- A warning names every constraint that needs a manual check: tags, URLs, and other values that are not version ranges, and Go requirements on another major version, because the import path changes too. Local paths are left alone.
- Prereleases add no handoff changesets and do not change other cohorts' constraints.
- Dependencies that do not propagate, such as those with `parent_bump = "none"`, are not handed off.
- Versions in the root `[workspace.dependencies]` table are updated to the new version under every policy, even when their range already allows it, because the whole Cargo workspace shares them.

### All cohort keys

`[cohort.<id>]` accepts these keys. Packages and groups that no cohort lists use the default column, because `default` has no table of its own:

| Key                  | Default                                                                                     | What it does                                                                                  |
| -------------------- | ------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------- |
| `members`            | Required, at least one                                                                      | The package and group ids that release together.                                              |
| `latest`             | `true` for the cohort with the `version_format = "primary"` owner, or `default` without one | Gives the GitHub `Latest` badge to this cohort's releases. At most one cohort can set `true`. |
| `cross_cohort_bumps` | `"handoff"`                                                                                 | What happens to this cohort when a dependency in another cohort is released.                  |
| `pull_requests`      | Every key inherited                                                                         | This cohort's release pull request settings, listed below.                                    |

Each key of `[cohort.<id>.pull_requests]` that you leave out comes from the same key in `[source.pull_requests]`. The default applies when neither sets it. A list such as `labels` replaces the inherited one:

| Key                   | Default                                 | What it does                                                                                                                        |
| --------------------- | --------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| `strategy`            | `"rolling"`                             | `"rolling"` rebuilds the pull request on every change. `"cut"` freezes it.                                                          |
| `title`               | `"chore(release): prepare release"`     | Pull request title. `(<id>)` is appended if it does not contain `{{ cohort }}`.                                                     |
| `commit_subject`      | The cohort's `title`                    | Subject of the release commit. `(<id>)` is appended the same way.                                                                   |
| `labels`              | `["release", "automated"]`              | Pull request labels. `release:<id>` is always added.                                                                                |
| `auto_merge`          | `false`                                 | Asks the provider to merge the pull request when its checks pass.                                                                   |
| `verified_commits`    | `false`                                 | On GitHub Actions, tries to replace the pushed release commit with one that GitHub verifies.                                        |
| `body_style`          | `"full"`                                | `"full"` includes the release notes. `"summary"` lists only the targets and changelog paths.                                        |
| `max_body_chars`      | The provider's limit, `65536` on GitHub | Longest pull request body, in characters.                                                                                           |
| `cut.branch_template` | `"release/{{ cohort }}/{{ cut_id }}"`   | The frozen branch of a cut.                                                                                                         |
| `cut.trigger`         | `"sticky"`                              | With `"sticky"`, a release run leaves an open cut frozen. With `"manual"`, every release run cuts again, so run it only on request. |
| `cut.source_commit`   | `"latest_green"`                        | Cuts from the newest base commit whose checks passed. `"head"` uses the newest commit.                                              |
| `cut.refresh_command` | `"/refresh"`                            | The comment that the status banner tells reviewers to write. Your workflow has to react to it.                                      |
| `cut.status_banner`   | `true`                                  | Shows in the pull request how far the base branch has moved since the cut.                                                          |
| `cut.retention`       | `"delete"`                              | Deletes the frozen branch after publishing, or keeps it with `"keep"`.                                                              |

- The `cut.*` keys go in `[cohort.<id>.pull_requests.cut]`. Each one inherits separately from `[source.pull_requests.cut]`, and they only matter when the cohort uses `strategy = "cut"`.
- The `default` cohort cuts from `release/{{ cut_id }}`, or from `release/{{ cohort }}/{{ cut_id }}` when another cohort cuts too.
- `enabled`, `base`, `branch_prefix`, and `sync` exist only in `[source.pull_requests]`. Validation rejects them in a cohort.

### Rules for ids and members

- Cohort ids must match `^[a-z0-9]+(?:[-_][a-z0-9]+)*$`. `default`, `release`, and `all` are reserved.
- Unassigned owners belong to the implicit `default` cohort, configured through `[source.pull_requests]`. Explicit `--cohort default` remains selectable even when every package and group belongs to a named cohort.
- `members` must be non-empty and disjoint across cohorts; list each `[group.<id>]` as a whole rather than individual group members.
- Owners that inherit Cargo `[workspace.package].version`, share a `versioned_files` path (including glob matches), or write the same changelog path must stay in one cohort; append-mode `[changelog.outputs.*]` entries cannot span cohorts.

### Run one release job per cohort

Each cohort owns one release pull request:

| Part                     | Named cohort                                                                                                  | `default` cohort                      |
| ------------------------ | ------------------------------------------------------------------------------------------------------------- | ------------------------------------- |
| Head branch              | `<branch_prefix>/<cohort>`, whatever the command is called                                                    | `<branch_prefix>/<command>`, as today |
| Title and commit subject | The effective template with `{{ cohort }}` rendered; `(<cohort>)` is appended when the template never uses it | The configured template               |
| Labels                   | The effective `labels` plus `release:<cohort>`                                                                | The configured `labels`               |
| Body                     | Names the cohort, lists pending upstream cohorts, and ends with a hidden marker naming the managing cohort    | The same                              |

Release one cohort per run, for example from a matrix over `monochange cohorts list --format json`. `--cohort all` works only for dry runs.

```bash
monochange run release-pr --cohort backend
```

To skip the cohorts whose release pull request is still current, build the matrix from the cohorts that changed since the last push instead:

```bash
set -euo pipefail

if [[ "${BEFORE:-}" =~ ^0*$ ]]; then
  # No previous commit: a new branch, or a scheduled or manual run.
  cohorts="$(monochange cohorts list --format json-min | jq -c '[.cohorts[].id]')"
else
  cohorts="$(monochange cohorts affected --since "$BEFORE" --format json-min --jq .affected)"
fi

echo "cohorts=$cohorts" >> "$GITHUB_OUTPUT" # cohorts=["backend","sdk"]
```

On GitHub, set `BEFORE` to `${{ github.event.before }}` in the step's `env`, and check out the full history with `fetch-depth: 0`. On a branch's first push it is all zeros, which is not a commit, so the script lists every cohort. That list needs the separate `jq` program, because the built-in `--jq` selects values but cannot build an array.

Read the output into the matrix with `fromJSON`, and skip the matrix job when the list is `[]`. Rerun failed or cancelled jobs, because the next push only compares its own changes. A scheduled or manual run has no `BEFORE`, so it lists every cohort and also catches up.

The release job needs a token as well as permissions: GitHub does not pass its token to `run` steps, so set `GITHUB_TOKEN` on the step that runs monochange. In this job, `cohorts` is the job that runs the script above and has a `cohorts` output:

```yaml
jobs:
  release-pr:
    needs: cohorts
    if: needs.cohorts.outputs.cohorts != '[]'
    runs-on: ubuntu-latest
    strategy:
      fail-fast: false
      matrix:
        cohort: ${{ fromJSON(needs.cohorts.outputs.cohorts) }}
    permissions:
      contents: write
      pull-requests: write
    steps:
      - uses: actions/checkout@v5
        with:
          fetch-depth: 0
      - run: npm install --global @monochange/cli
      - name: set the git identity for release commits
        run: |
          git config user.name "github-actions[bot]"
          git config user.email "41898283+github-actions[bot]@users.noreply.github.com"
      - run: monochange run release-pr --cohort "$COHORT"
        env:
          COHORT: ${{ matrix.cohort }}
          GITHUB_TOKEN: ${{ github.token }}
```

- **Both backends** need `GITHUB_TOKEN` and `pull-requests: write`, because monochange closes an empty cohort's pull request with that token, even with `backend = "hosted"`. Without a token, the job of an empty cohort fails.
- **Local backend:** monochange commits and pushes with git, so it needs `contents: write`, the credentials that `actions/checkout` saves, a git identity, and `fetch-depth: 0` to update an existing release branch. Allow GitHub Actions to create pull requests in the repository's Actions settings. Make sure the repository has each `release:<cohort>` label and any other label you configure.
- **Hosted backend:** also grant `id-token: write` and set `MONOCHANGE_RELEASE_BACKEND: hosted` in the release step's `env`. Remove the git identity step and set `persist-credentials: false` on the checkout. Keep `contents: write`, which lets the token upload the release files. See [GitHub App installation](https://monochange.dev/book/guide/github-app).

| Change since the ref                                                                                                                       | Affected cohorts                                                            |
| ------------------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------- |
| A changeset was added, edited, renamed, removed, or moved to another cohort                                                                | Its current and previous cohorts, including one that has no changesets left |
| A cohort's prerelease state or release record                                                                                              | That cohort                                                                 |
| A file that a pending release writes: manifest, changelog, versioned file, shared lockfile, or a dependency constraint in another cohort   | Every cohort whose release writes it                                        |
| Another cohort's manifest: the version of a package this cohort depends on, or its dependency on a package this cohort is about to release | The cohort that reads it                                                    |
| The pending upstream packages or groups that a cohort's release pull request lists                                                         | That cohort, if it has a pending release                                    |
| `monochange.toml` or `.monochange/overrides.toml`, a ref that is not an ancestor of `HEAD`, or an earlier changeset that cannot be parsed  | Every cohort                                                                |
| Source files without a changeset                                                                                                           | None                                                                        |

- A cohort whose release cannot be planned is also affected, so that its own job reports the error.
- Uncommitted and untracked files count as changes. The command writes no files and makes no network requests.
- After a force push, or on a branch that is behind its base, the ref is not an ancestor. Pass the merge base to compare a branch with its base: `--since "$(git merge-base origin/main HEAD)"`.
- JSON output has the ids in `affected`, the resolved commit in `since`, and every cohort in `cohorts` with its `reasons`. Each reason has a `kind` (`configuration`, `history`, `changesets`, `release_state`, `release_files`, `upstream_changesets`, `dependencies`, or `planning`) and the changed `paths`. When a cohort's changesets or release state changed, its other reasons are not listed.
- Tags, dates, and environment variables are not part of the comparison.
- The command does not analyze source code, but preparing a release does, so a source-only change can raise the bump of a pending release without its cohort being listed. If you rely on that analysis instead of changesets, build the matrix from `monochange cohorts list` on every push.

When the selected cohort has nothing to release, `OpenReleaseRequest` closes that cohort's open release pull request instead of failing, so do not gate the step on `number_of_changesets`. It only closes a pull request that uses the cohort's exact head branch and base in the same repository and carries the cohort's marker. A pull request without the marker, such as one opened by hand or before cohorts were adopted, is reported and left open. Closing uses the provider API with the workflow's own token, even with `backend = "hosted"`, so on GitHub grant the job `pull-requests: write` and set `GITHUB_TOKEN` on the release step, as in the job above.

On GitHub, a release command also leaves a cohort's open pull request alone when publishing it again would change nothing, so its branch and running checks survive unrelated pushes. There is no release commit, push, or hosted app call. The output says `(skipped)`, and the JSON output has the cohort and its pull request number:

```json
{ "current_release_request": { "cohort": "sdk", "number": 7 } }
```

This needs no configuration, but all of these must hold:

- The workflow ends with `PrepareRelease`, an optional `CommitRelease`, and `OpenReleaseRequest`. A `Command` or any other step between or after them always updates the pull request. Steps before `PrepareRelease` are fine.
- The same command prepared the release, and the workspace has no other changed files.
- The checkout is at the tip of the base branch, and GitHub confirms that the pull request matches, has no conflicts, and does not have to be up to date with its base.

If any of this is false or unknown, the pull request is updated as usual. A failed lookup, for example without `GITHUB_TOKEN`, prints a warning and also updates it. Dry runs do not look.

### Update a current pull request with `--refresh`

`--refresh` works only on a command that declares it. To update a current pull request anyway, add a `refresh` input to the command's existing `inputs`, and run `monochange run release-pr --cohort sdk --refresh`. The steps do not need to forward it:

```toml
[cli.release-pr]
inputs = [
	# keep the command's other inputs
	{ name = "refresh", type = "boolean", default = false },
]
```

- File contents are not compared. A release commit that was amended by hand but kept its message counts as current until you use `--refresh`.
- `PrepareRelease` still writes locally before the check: versions, changelogs, and deleted changesets stay uncommitted in the checkout. Running the same command again reuses that prepared release as long as the commit, configuration, and files stay the same. Once any of them changes, `PrepareRelease` stops with an error if one of the cohort's committed changesets is deleted in the checkout, because releasing without it could close or overwrite the pull request. Use a fresh checkout for each run, as CI jobs do, or restore every file the earlier run changed, not only the changesets. To drop a changeset from the release, commit its deletion. Dry runs and other cohorts are not stopped.

monochange refuses to write a release request when a command name would put the `default` cohort on a named cohort's branch, when another cohort's release branch is checked out (including the `default` cohort's `<branch_prefix>/<command>` branch), or when `max_body_chars` is too small for the cohort line and marker in the pull request body.

The pull request body lists every other cohort that has pending changesets for a package or group this release depends on, directly or through other packages:

```markdown
- cohort: `backend`
- unreleased changes in upstream cohorts (release them first if this release needs their changes):
  - `sdk`: `core`
```

Development dependencies, changesets that only use the `none` bump, and the handoff changesets this release writes are not listed. The list is information only. It is rebuilt on every update, so it goes away once the upstream cohorts are released. If `max_body_chars` leaves too little room, the body names only the cohorts, then only their number, and finally omits the list.

### Publish and keep state per cohort

Before publishing, `monochange publish readiness` checks the registries for every version that a released package requires from another cohort. It warns by default. To stop a release from publishing before its upstream cohorts, block instead and publish only what the resulting artifact calls ready:

```bash
monochange publish readiness --from HEAD --cross-cohort-dependencies block --output .monochange/local/readiness.json
monochange step plan-publish-rate-limits --readiness .monochange/local/readiness.json --format json
```

See [`PublishReadiness`](https://monochange.dev/book/reference/cli-steps/20-publish-readiness#dependencies-on-other-cohorts) for the findings and their limits.

`tag-release`, `publish-release`, `publish-packages`, and `plan-publish-rate-limits` need no `--cohort`: the release record names its cohort, and their JSON output includes `cohort` for a named one. On GitHub, `PublishRelease` sends `make_latest` for every release. Only the cohort marked `latest` takes the `Latest` badge, on its `version_format = "primary"` owner when it has one; drafts and prereleases never do. Without `[cohort.*]`, `make_latest` is not sent.

Each GitHub release of a workspace with cohorts also ends with a hidden HTML comment. It names the cohort and the pull requests whose changesets the release contains, so that monochange.dev marks only their [feedback](https://monochange.dev/book/guide/feedback-agent-builds) as shipped. The comment counts towards `[source.releases].max_body_chars`, and longer notes are shortened to keep it. If you edit a draft before you publish it, leave the comment in place: without it, the release marks all merged feedback of the repository as shipped, and a damaged one marks none.

Prerelease state is committed per cohort, so preparing one cohort never changes another cohort's counters, stable baselines, or reported changesets:

| Cohort                                       | Prerelease state file                        |
| -------------------------------------------- | -------------------------------------------- |
| `default`, and workspaces without `[cohort]` | `.monochange/prerelease-state.json`          |
| `[cohort.<id>]`                              | `.monochange/prerelease-state/<cohort>.json` |

When every member of a cohort, including `default`, graduates to stable, `PrepareRelease` deletes that cohort's file and lists it in `changed_files`, so the release commit carries the deletion. Commit both locations; only `.monochange/local/` is ignored.

Adding, renaming, or removing a cohort changes which file its members use. monochange never moves the entries itself: `prepare-release` stops for the affected cohorts, and `monochange step validate` lists every entry that is in the wrong file. For a workspace that already has prerelease state, move it in the same change that adds `[cohort.<id>]`:

1. Copy `.monochange/prerelease-state.json` to `.monochange/prerelease-state/<cohort>.json` for each cohort named in the error.
2. In every file, keep only that cohort's own `packages`, `groups`, and `settled_changeset_targets`. Leave the versions and `release_note_changesets` as they are.
3. Delete a file that has no entries left, then run `monochange step validate`.

A state file that is malformed or has an unsupported `schema_version` stops every cohort, because it could hold any member's series. Restore it from git history rather than deleting it.

A workspace that already defines a `[cli.cohorts]` workflow keeps running it as `monochange cohorts` until it declares its first `[cohort.<id>]`. From then on `monochange cohorts` is the built-in command, and the workflow stays available as `monochange run cohorts`.

<!-- {/configurationReleaseCohortsDetails} -->

## Versioned files

`versioned_files` are additional managed files beyond native manifests.

Examples:

```toml
# package-scoped shorthand infers the package ecosystem
versioned_files = ["Cargo.toml"]
versioned_files = ["**/crates/*/Cargo.toml"]

# explicit typed entries remain available
versioned_files = [{ path = "group.toml", type = "cargo", name = "sdk-core" }]
versioned_files = [{ path = "docs/version.txt", type = "cargo" }]
versioned_files = [
	{ path = "Cargo.toml", type = "cargo", fields = ["workspace.metadata.bin.monochange.version"], prefix = "" }, # bare version, e.g. 1.2.3
]
versioned_files = [
	{ path = "package.json", type = "npm", fields = ["metadata.bin.monochange.version"] },
]

# generic format entries update explicit fields in non-ecosystem files
versioned_files = [
	{ path = "metadata.json", format = "json", fields = ["release.version"] },
	{ path = "tools.toml", format = "toml", fields = ["tool.sdk.version"] },
	{ path = "pubspec-overrides.yaml", format = "yaml", fields = ["metadata.sdkVersion"] },
	{ path = ".env", format = "env", fields = ["VERSION"] },
]

# ecosystem-level defaults inherited by matching packages
[ecosystems.npm]
versioned_files = ["**/packages/*/package.json"]
```

Typed manifest entries can update dependency sections and arbitrary string fields inside TOML or JSON manifests. Dependency targets in `versioned_files` must reference declared package ids. Groups must use explicit typed entries because monochange cannot infer a group ecosystem from a bare string.

### Value templates

A versioned file can render a whole value instead of the plain version. This is how a store build number reaches a `pubspec.yaml` or an Expo `app.json`:

```toml
[[package.app.versioned_files]]
path = "pubspec.yaml"
type = "dart"
value_template = "{{ identity }}+{{ build }}"
```

The template sees the full variable namespace, including values declared with `[package.<id>.values.<id>]`. See [Release values and version schemes](#release-values-and-version-schemes).

A package's own ecosystem manifest must stay a plain `SemVer`, so `value_template` on that path rejects calendar, ordinal, and counter variables with a configuration error. Move store values into a separate versioned file, or set `version_source = "tag"` when the manifest cannot carry a SemVer version at all.

### Dependency prefixes

Typed entries write internal dependency references with a range prefix. Set `prefix` on an entry to control it exactly. Accepted values are `"^"`, `"~"`, `">="`, `"="`, `"v"`, or `""` for a bare version:

```toml
versioned_files = [
	# write internal npm dependencies as tilde ranges, e.g. "~1.2.3"
	{ path = "package.json", type = "npm", fields = ["dependencies"], prefix = "~" },
]
```

Resolution order for the prefix:

1. the entry's `prefix`
2. `[ecosystems.<type>] dependency_version_prefix` (see the `[ecosystems.*]` reference in [Ecosystems](ecosystems.md))
3. the ecosystem default: `^` for npm and dart; `>=` for python; `v` for go; empty for cargo

The prefix applies to internal dependency references only. The package's own `version` field is written without it. `format` entries ignore `prefix` and always write the bare version, and `regex` entries cannot set `prefix`. `monochange versions sync --strategy` uses its own fixed per-ecosystem prefixes and ignores `dependency_version_prefix`; see [Internal dependency versions](../reference/versions.md) for that table.

### Format versioned files

Use `format` when a version lives in a structured or key/value file that should not receive ecosystem-specific dependency handling. Supported values are `json`, `toml`, `yaml`, `yml`, and `env`.

```toml
[package.core]
path = "crates/core"
versioned_files = [
	{ path = "metadata.json", format = "json", fields = ["release.version"] },
	{ path = ".env", format = "env", fields = ["VERSION"] },
]
```

Key rules:

- `format` entries cannot set `type` or `regex`
- `fields` is required and must name every value to update; monochange does not infer ecosystem defaults in format mode
- JSON, TOML, YAML, and YML fields use dot-separated object/table paths such as `release.version`
- env fields use exact keys such as `VERSION` and update existing `KEY=value` or `export KEY=value` lines
- field names can include `{{ name }}` and `{{ version }}` placeholders for simple context-aware paths or keys

### Regex versioned files

<!-- {=configurationRegexVersionedFilesSnippet} -->

Regex entries let you version-stamp any plain-text file, such as README badges, download links, or install scripts, without needing an ecosystem-specific parser. The regex must contain a named `version` capture group; monochange replaces the captured substring with the new version while preserving the surrounding text.

```toml
[package.core]
path = "crates/core"
versioned_files = [
	# update a download link in the README
	{ path = "README.md", regex = 'https://example\.com/download/v(?<version>\d+\.\d+\.\d+)\.tgz' },
	# update a version badge
	{ path = "README.md", regex = 'img\.shields\.io/badge/version-(?<version>\d+\.\d+\.\d+)-blue' },
]

[group.sdk]
packages = ["core", "cli"]
versioned_files = [
	# update the install script across all packages (glob pattern)
	{ path = "**/install.sh", regex = 'SDK_VERSION="(?<version>\d+\.\d+\.\d+)"' },
]

[ecosystems.cargo]
versioned_files = [
	# update a workspace-wide version constant
	{ path = "crates/constants/src/lib.rs", regex = 'pub const VERSION: &str = "(?<version>\d+\.\d+\.\d+)"' },
]
```

Key rules:

- `regex` entries cannot set `type`, `prefix`, `fields`, or `name`: they operate on raw text
- the regex must include a `(?<version>...)` named capture group
- the `path` field supports glob patterns (e.g. `**/README.md`)
- regex entries work on packages, groups, and ecosystem-level `versioned_files`

<!-- {/configurationRegexVersionedFilesSnippet} -->

## Lockfile commands

By default monochange rewrites supported lockfiles directly from the release plan. That keeps normal `monochange run release` runs close to `--dry-run` speed instead of launching package managers just to rewrite workspace version strings.

Built-in direct lockfile updates cover:

- Cargo: `Cargo.lock`
- npm-family: `package-lock.json`, `pnpm-lock.yaml`, `bun.lock`, and `bun.lockb`
- Dart / Flutter: `pubspec.lock`

<!-- {=pythonLockfileCommandInference} -->

For Python projects, monochange infers package-manager commands instead of mutating lockfiles directly: `uv.lock` uses `uv lock`, and `poetry.lock` uses `poetry lock`. Poetry 2 preserves existing locked versions by default; its removed `--no-update` option must not be added. Unknown Python lockfile names are skipped rather than guessed.

<!-- {/pythonLockfileCommandInference} -->

If you configure `lockfile_commands` for an ecosystem, monochange stops using the built-in direct updater for that ecosystem and those commands fully own lockfile refresh. Use that escape hatch only when your workspace needs package-manager-side regeneration beyond version rewrites.

For Cargo specifically, monochange no longer falls back to `cargo generate-lockfile` automatically when a lockfile looks incomplete. That keeps `monochange run release` on the fast path and leaves the final dependency-resolution refresh under your control: either configure `[ecosystems.cargo].lockfile_commands` explicitly or run `cargo generate-lockfile` / `cargo check` yourself afterwards.

If you want to measure that tradeoff before opting into a refresh command, run the `prepare_release_apply_cargo_lockfile_refresh` Criterion benchmark. It compares the default `direct_rewrite` path against an explicit `full_refresh_command` run on the same synthetic Cargo workspace.

```toml
[ecosystems.npm]
lockfile_commands = [
	{ command = "pnpm install --lockfile-only", cwd = "packages/web" },
	{ command = "npm install --package-lock-only", cwd = "packages/legacy", shell = true },
]
```

`cwd` is resolved relative to the workspace root. `shell = false` runs the command directly, `shell = true` uses `sh -c`, and `shell = "bash"` uses a custom shell binary.

## Formatting configuration

Run `monochange format` to rewrite `monochange.toml` in the canonical layout. The command preserves comments, keeps the file header at the top, and formats the result with monochange's built-in taplo configuration:

- Top-level sections appear in this order: `defaults`, `changelog`, `version_scheme`, `package`, `group`, `cohort`, `lints`, `ecosystems`, `source`, `prerelease`, `changesets`, `cli`, then `ci`.
- `[package.*]`, `[group.*]`, `[cohort.*]`, `[version_scheme.*]`, `[ecosystems.*]`, and `[cli.*]` tables are sorted alphabetically by id.
- Each `[group.<id>].packages` and `[cohort.<id>].members` array is sorted alphabetically.
- A section header comment stays at the start of its section when the first table moves.
- `[cli.*]` workflow commands stay at the end of the file.

Use `monochange format --check` in CI to fail when the file needs formatting without rewriting it. This repository runs the check from `lint:monochange`, which the CI lint job invokes.

```bash
monochange format
monochange format --check
```

## CLI commands

CLI workflow commands are user-defined commands that run as `monochange run <command>`, or as `monochange <command>` when no built-in command has that name. Each `[cli.<command>]` table in `monochange.toml` defines one workflow with its own help text, inputs, and ordered step list.

`monochange init` writes a minimal starter config and does not seed default `[cli.*]` workflow aliases. Add `[cli.<command>]` tables only for repository-specific workflows that need to chain multiple steps, expose custom names, or run shell `Command` steps.

Built-in steps are also available directly as immutable `monochange step <name>` commands. The binary generates those commands from the step schemas, so `monochange step discover`, `monochange step prepare-release`, `monochange step affected-packages`, and the other step commands do not require config entries. Use `monochange step <name>` in CI when you want a stable built-in operation without depending on a repository-defined wrapper.

Some top-level names are reserved for binary commands, including `init`, `format`, `mcp`, `help`, `version`, `analyze`, `check`, and `step`. The `step` command namespace is reserved for immutable built-in step commands, and `run` is reserved for executing configured workflows. Do not define `[cli.step]` or `[cli.run]` tables.

<!-- {=cliStepExplicitInputInheritance} -->

## Explicit step input inheritance

Config-defined workflow commands have two input layers:

1. `[[cli.<command>.inputs]]` declares the flags and arguments accepted by `monochange run <command>`.
2. `inputs` on each step decides which of those parsed command inputs are visible while that step runs.

Command inputs are **not inherited automatically**. A step receives a command input only when the step explicitly lists it. This makes wrappers predictable when a command-level flag and a step-specific input share the same name.

Use the array shorthand when a step should inherit command inputs unchanged:

```toml
[cli.discover]
inputs = [
	{ name = "format", type = "choice", choices = ["text", "json", "json-min"], default = "text" },
]
steps = [
	{ type = "Discover", inputs = ["format"] },
]
```

Use the map form when a step needs fixed values, renamed values, templates, or a mixture of inherited and overridden values:

```toml
[cli.release-pr]
inputs = [
	{ name = "format", type = "choice", choices = ["text", "json", "json-min", "markdown"], default = "text" },
	{ name = "open_as_draft", type = "boolean", default = false },
]
steps = [
	{ type = "PrepareRelease", inputs = ["format"] },
	{ type = "OpenReleaseRequest", inputs = { format = "markdown", draft = "{{ inputs.open_as_draft }}" } },
]
```

Step-local `when` expressions and command templates evaluate against the same explicit step input context. If a `when` condition references `inputs.publish`, the step must include `publish` in its `inputs` array or map. Use `inputs = ["publish"]` for unchanged inheritance, or `inputs = { publish = "{{ inputs.publish }}" }` when you need the map form for other overrides.

Override values in the map form accept native TOML literals: strings, booleans, integers, and floats. Booleans stay booleans in the parsed model and are stringified to `"true"`/`"false"` when the step runs; numbers are coerced to their string form at parse time, so writing `{ jobs = 4, ratio = 2.5 }` is exactly the same as writing `{ jobs = "4", ratio = "2.5" }`:

```toml
[[cli.release.steps]]
name = "publish"
type = "Command"
command = "npm publish --jobs {{ inputs.jobs }}"
inputs = { jobs = 4, dry_run = true }
```

### Interactive command steps

Add an explicit `interactive` boolean input to the command, pass it to a `Command` step, and run the workflow with `--interactive` when you want the command to own the terminal. The step inherits stdio for that run, so prompts and terminal UIs work, and the progress spinner is suppressed while the command runs.

```toml
[cli.publish]
help_text = "Publish packages"

[[cli.publish.inputs]]
name = "interactive"
type = "boolean"
default = false

[[cli.publish.steps]]
name = "publish"
type = "Command"
command = "npm publish"
inputs = ["interactive"]
```

```bash
monochange run publish --interactive
```

Leave `interactive` unset (the default) for CI and scripted runs so those commands stay non-interactive. Interactive steps do not capture output: `steps.<id>.stdout` and `steps.<id>.stderr` are empty for them, so downstream steps cannot read what an interactive command printed.

Built-in `monochange step <name>` commands are different: they are generated directly from the step schema, so their CLI flags map to that single step without a `[cli.*]` wrapper.

<!-- {/cliStepExplicitInputInheritance} -->

<!-- {=configurationWorkflowsSnippet} -->

```toml
[changelog]
templates = [
	"#### {{ summary }}\n\n{{ details }}\n\n{{ context }}",
	"#### {{ summary }}\n\n{{ context }}",
	"#### {{ summary }}\n\n{{ details }}",
	"- {{ summary }}",
]

[package.core]
path = "crates/core"

[package.core.changelog.types]
security = { bump = "patch", section = "security" }

[cli.discover]
help_text = "Discover packages across supported ecosystems"

[[cli.discover.inputs]]
name = "format"
type = "choice"
choices = ["text", "json", "json-min"]
default = "text"

[[cli.discover.steps]]
name = "discover packages"
type = "Discover"
inputs = ["format"]

[cli.release]
help_text = "Prepare a release from discovered change files"

[[cli.release.inputs]]
name = "format"
type = "choice"
choices = ["text", "json", "json-min"]
default = "text"

[[cli.release.steps]]
name = "prepare release"
type = "PrepareRelease"
inputs = ["format"]

[cli.publish-release]
help_text = "Prepare a release and publish provider releases"

[[cli.publish-release.inputs]]
name = "format"
type = "choice"
choices = ["text", "json", "json-min"]
default = "text"

[[cli.publish-release.steps]]
name = "prepare release"
type = "PrepareRelease"
inputs = ["format"]

[[cli.publish-release.steps]]
name = "publish release"
type = "PublishRelease"
inputs = ["format"]

[[cli.publish-release.steps]]
name = "comment released issues"
type = "CommentReleasedIssues"

[cli.release-pr]
help_text = "Prepare a release and open or update a provider release request"

[[cli.release-pr.inputs]]
name = "format"
type = "choice"
choices = ["text", "json", "json-min"]
default = "text"

[[cli.release-pr.steps]]
name = "prepare release"
type = "PrepareRelease"
inputs = ["format"]

[[cli.release-pr.steps]]
name = "open release request"
type = "OpenReleaseRequest"
inputs = ["format"]

[cli.affected]
help_text = "Evaluate pull-request changeset policy"

[[cli.affected.inputs]]
name = "format"
type = "choice"
choices = ["text", "json", "json-min"]
default = "text"

[[cli.affected.inputs]]
name = "changed_paths"
type = "string_list"
required = true

[[cli.affected.inputs]]
name = "label"
type = "string_list"

[[cli.affected.steps]]
name = "evaluate affected packages"
type = "AffectedPackages"
inputs = ["format", "changed_paths", "label"]
```

<!-- {/configurationWorkflowsSnippet} -->

CLI command interpolation variables:

<!-- {=configurationWorkflowVariables} -->

- built-in command variables are available directly as `{{ version }}`, `{{ group_version }}`, `{{ released_packages }}`, `{{ changed_files }}`, and `{{ changesets }}`
- command templates can read CLI inputs through `{{ inputs.name }}`
- every step can override the inputs it receives with `inputs = { ... }`; direct references like `"{{ inputs.labels }}"` preserve list and boolean values when rebinding to built-in steps
- built-in commands already attach descriptive step `name` labels such as `prepare release` and `publish release`; keep or replace those labels when you want progress output to stay readable
- custom command variables become available when `variables` is present: map your own names to variables such as `version`, `group_version`, `released_packages`, `changed_files`, and `changesets`
- `always_run = true` on any step causes it to run even when a previous step has failed, which is useful for cleanup, notification, or dry-run preview steps
- `update_release_json = true` on a `CommitRelease` step allows the step to create or overwrite the release record file when it is missing or differs from the expected content; the default (`false`) treats a missing or mismatched record as an error
- `dry_run_command` on a `Command` step replaces `command` only when the CLI command is run with `--dry-run`
- `dry_run = true` on a `[cli.<command>]` table forces the entire command to run in dry-run mode even when the user does not pass `--dry-run`
- `shell = true` runs the command through the current shell; the default mode runs the executable directly after shell-style splitting

<!-- {/configurationWorkflowVariables} -->

Performance tip: keep the default `monochange run release` path focused on built-in steps such as `PrepareRelease`. Arbitrary `Command` steps shell out to external tools, so expensive follow-up work like formatting, validation, publishing, or pushes should usually be gated behind an explicit input such as `when = "{{ inputs.commit }}"` if you want local release preparation to stay sub-second.

`RetargetRelease` is intentionally different from `PrepareRelease`-driven steps. It operates from git history plus source/provider information, discovers the durable `ReleaseRecord`, and then exposes structured `retarget.*` outputs for later command steps.

See [Repairable releases](./12-repairable-releases.md) for when to use `monochange step retarget-release` versus publishing a new patch release.

## Release titles

Every release renders two titles from minijinja templates: the **release title** becomes the provider release name (the GitHub, GitLab, Gitea, or Forgejo release heading), and the **changelog version title** becomes the `##` heading at the top of that release's entry in each changelog file. They answer different questions — the provider release is attached to its tag and covers one release, while a changelog file spans every version — so they are configured separately.

Each title resolves most-specific-first: `release_title` (or `changelog_version_title`) on the package or group, then `[defaults].release_title` (or `[defaults].changelog_version_title`), then a built-in default chosen by the owner's `version_format`:

| Owner version format | Built-in release title                 | Built-in changelog version title                                                                                                    |
| -------------------- | -------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| `primary`            | `v{{ version }} ({{ date }})`          | `[{{ version }}]({{ tag_url }}) ({{ date }})` when a source is configured, otherwise `{{ version }} ({{ date }})`                   |
| `namespaced`         | `{{ id }} v{{ version }} ({{ date }})` | `{{ id }} [{{ version }}]({{ tag_url }}) ({{ date }})` when a source is configured, otherwise `{{ id }} {{ version }} ({{ date }})` |

Both templates render with these variables:

- `{{ id }}` — the release owner: the package or group id
- `{{ version }}` — the planned version, without a `v` prefix
- `{{ previous_version }}` — the version of the previous release tag, empty for a first release
- `{{ date }}`, `{{ time }}`, `{{ datetime }}` — the release date and time
- `{{ changes_count }}` — the number of changesets in the release
- `{{ tag_url }}` — the URL of the release tag on the provider
- `{{ compare_url }}` — the provider comparison URL between the previous tag and this one

```toml
[defaults]
# Name every release after its owner with the tag-style version.
release_title = "{{ id }} v{{ version }} ({{ date }})"

[group.sdk]
release_title = "SDK {{ version }} ({{ date }})" # override for one group
```

Titles are rendered once, when the release is prepared. The rendered release title is persisted in the release record, so publishing the provider release from git history (`monochange step publish-release --from-ref HEAD`) replays the exact prepare-time title and date; records written before schema v0.9 carry no persisted title and fall back to the built-in default for the target's version format, dated from the record.

Changelog files read newest first. When a release is prepared, monochange inserts the new section directly above the first `##` heading in the file that contains a semantic version. Any text may surround the version, so the built-in primary heading (`## [1.2.3](…) (2026-04-06)`), the namespaced heading that leads with the owner id (`## core [1.2.3](…) (2026-04-06)`), and a custom heading such as `## Release v1.2.3` all mark an earlier release. Everything above that heading stays in place, including the file's title, its introduction, and `##` headings without a version such as `## Unreleased`. A file with no release heading yet gets the new section after its existing content, and a missing or empty file starts with the changelog's `initial_header`.

Two rules follow from this. A custom `changelog_version_title` must render `{{ version }}`, otherwise monochange cannot find earlier releases and appends each new one to the end of the file. An introduction must not put a version number in a `##` heading, because monochange would treat that heading as the newest release; use a `###` heading there instead.

## GitHub release settings

Use `[source]` plus `[source.releases]` when you want command steps such as `PublishRelease` to derive repository release payloads from the prepared release. GitHub remains the default provider when `provider` is omitted. Add `[source.releases]` to restrict tag and publish operations to commits reachable from allowed release branches; `branches` accepts multiple names and glob patterns such as `release/*`.

<!-- {=configurationGitHubSnippet} -->

The `[source]` section configures provider integration for releases, pull requests, and changeset enforcement. GitHub is the default provider when `provider` is omitted.

For self-hosted instances, set `api_url` or `host` to your server's URL. These fields must use `https://`. Insecure `http://` schemes are rejected because API tokens would be transmitted in cleartext.

```toml
[source]
provider = "github"
owner = "ifiokjr"
repo = "monochange"
# Optional: GitHub Enterprise or a self-hosted instance.
# api_url = "https://github.company.com/api/v3"

[source.releases]
enabled = true
# Create the provider release as a draft.
draft = false
# Mark the provider release as a prerelease.
prerelease = false
# Render the release body from monochange notes.
source = "monochange"
# Restrict tag and publish operations to commits reachable from these branches.
branches = ["main", "release/*"]
# Refuse to tag from a non-matching branch.
enforce_for_tags = true
# Refuse to publish from a non-matching branch.
enforce_for_publish = true
# Allow release commits from any branch.
enforce_for_commit = false
changeset_context_timeout_seconds = 120

[source.pull_requests]
enabled = true
# Head branch for the release PR.
branch_prefix = "monochange/release"
base = "main"
title = "chore(release): prepare release"
# Optional: override the release commit subject while keeping `title` for the
# release PR title. When omitted, the commit subject falls back to `title`.
# commit_subject = "chore(release): prepare release"
labels = ["release", "automated"]
auto_merge = false
# How much of the release notes the release PR body carries.
# "full" inlines every target's notes; "summary" renders only the header,
# the target list, and the changelog paths.
body_style = "full"
# Optional: cap the rendered release PR body in characters. Defaults to the
# provider's own limit (65536 for GitHub). Notes that do not fit are dropped
# from the end and replaced with a pointer to the changelog files.
# max_body_chars = 65536

[changesets.affected]
enabled = true
# Fail the check when coverage is missing.
required = true
skip_labels = ["no-changeset-required"]
# Explain the failure on the pull request.
comment_on_failure = true
changed_paths = ["crates/**", "packages/**", "npm/**", "skills/**"]
ignored_paths = [
	"docs/**",
	"specs/**",
	"readme.md",
	"CONTRIBUTING.md",
	"license",
]

[changesets.classification]
# Labels that skip `monochange change classify` for the pull request.
skip_labels = ["release"]
```

`[source.pull_requests]` applies to the whole repository: it configures monochange's single release pull request, not an independent pull request per package or group. For separate release pull requests, use [release cohorts](https://monochange.dev/book/guide/18-release-cohorts). Placing `pull_requests` under `[package.<id>]` or `[group.<id>]` fails validation, whether written inline or as a nested table; remove it there and keep only repository-wide pull request settings under `[source.pull_requests]`.

<!-- {/configurationGitHubSnippet} -->

## Ecosystem settings

These settings are parsed from config and document intended control points for discovery:

<!-- {=configurationEcosystemSettingsSnippet} -->

Each `[ecosystems.<name>]` table configures discovery filtering, dependency version prefixes, extra versioned files, publish defaults, and lockfile commands. Setting `enabled = false` drops that ecosystem from discovery, `roots` restricts discovery to manifests under those repository-relative directories, and `exclude` omits manifests matching any listed glob pattern.

```toml
[ecosystems.cargo]
enabled = true
roots = ["crates"]
exclude = ["crates/experimental/**"]
# Range operator written into internal Cargo dependency references.
dependency_version_prefix = "^"
# Extra files to version-stamp in matching packages.
versioned_files = ["Cargo.toml"]
# Configuring this replaces the built-in direct lockfile rewrite for Cargo.
lockfile_commands = [{ command = "cargo generate-lockfile" }]

[ecosystems.npm]
enabled = true
roots = ["packages"]
exclude = ["packages/fixtures/**"]
dependency_version_prefix = "^"
versioned_files = ["**/packages/*/package.json"]
lockfile_commands = [
	# `cwd` is relative to the workspace root.
	{ command = "pnpm install --lockfile-only", cwd = "packages/web" },
]

[ecosystems.dart]
enabled = true
lockfile_commands = [{ command = "flutter pub get", cwd = "packages/mobile" }]

[ecosystems.python]
enabled = true
# Without an explicit command, `uv.lock` uses `uv lock` and `poetry.lock` uses
# `poetry lock`. Other lockfile names are skipped.
lockfile_commands = [{ command = "uv lock" }]

[ecosystems.go]
enabled = true
# monochange infers `go mod tidy` for go.mod and go.sum refreshes.
lockfile_commands = [{ command = "go mod tidy" }]
```

<!-- {/configurationEcosystemSettingsSnippet} -->

## Changelog configuration

<!-- {=configurationPackageOverridesSnippet} -->

When `[defaults].package_type` is set, package entries may omit an explicit `type`.

Existing package and group changelogs support two appendable Markdown formats:

- `monochange` keeps the current heading-and-bullets layout
- `keep_a_changelog` renders section headings such as `### Features`, `### Fixes`, and `### Breaking changes`

Defaults can set a repository-wide changelog path pattern and format, while package and group changelog tables can override either field.

### Release-note streams and outputs

Streams separate the wording intended for different audiences without changing the changeset syntax. The built-in `default` stream always exists and preserves the current developer-oriented changelog behavior. A custom type opts into another stream with `stream`; types that omit it continue to use `default`.

Stream, output, type, and section ids must start with a lowercase letter and contain only lowercase letters, digits, and underscores. Use `user_notes`, not `user-notes`.

Each changeset file resolves to exactly one stream. If one implementation needs both developer-facing detail and user-facing wording, author two small changesets and choose a type from each stream. This keeps each entry understandable on its own and prevents internal details from leaking into product notes.

Audience belongs to the type, independently of the package's artifact type. The same app can use `fix` in `default` for deployment credentials and a configured product type for login behavior. Describe each stream's intended readers and exclusions in its `description`, and explain when to use each type in its `description`, so agents can choose from the repository's policy. Validate and preview the stream assignments, then review the prose; monochange routes the selected type without inferring an audience from the text.

```toml
[changelog.streams.user]
description = "Product release notes for app users"

[changelog.sections.native]
heading = "Native releases"
# Lower priority renders first and wins when one changeset targets several
# packages with different types.
priority = 5

[changelog.sections.app_features]
heading = "App features"
priority = 10

[changelog.types.native]
bump = "major"
section = "native"

[changelog.types.app_feature]
bump = "minor"
section = "app_features"
# Routes every changeset using this type into the `user` stream.
stream = "user"

[changelog.outputs.user]
stream = "user"
format = "json"
mode = "release"
path = "{{ path }}/release-notes/{{ version }}.json"
targets = ["app"]

[source.releases]
source = "monochange"
# Publish the `user` output as the hosted release body.
changelog_output = "user"
```

This example makes `native` a major bump in the default stream and `app_feature` a minor bump in the user stream. A mobile app can use that distinction to require an app-store release for `native` changes while letting an `app_feature` release ship through a patch system such as Shorebird.

### Configured sections and types extend the built-in set

`[changelog.sections]` and `[changelog.types]` add to the built-in vocabulary. A declared key overrides the built-in entry of the same name; every other built-in key stays available.

A type's `section` references an id such as built-in `feat` or `fix`, not a display label such as `Added` or `Fixed`. To use a custom label, declare the section first, for example `added = { heading = "Added", priority = 20 }` under `[changelog.sections]`, then set the type's `section = "added"`.

The built-in types include the semantic aliases and the stream types:

| Type       | Bump    | Section    |
| ---------- | ------- | ---------- |
| `major`    | `major` | `breaking` |
| `breaking` | `major` | `breaking` |
| `minor`    | `minor` | `feat`     |
| `feat`     | `minor` | `feat`     |
| `change`   | `minor` | `change`   |
| `patch`    | `patch` | `fix`      |
| `fix`      | `patch` | `fix`      |
| `refactor` | `patch` | `refactor` |
| `none`     | `none`  | `none`     |
| `docs`     | `none`  | `docs`     |
| `security` | `none`  | `security` |
| `test`     | `none`  | `test`     |

Adding one custom type therefore does not remove the aliases:

```toml
[changelog.types.app_feature]
bump = "minor"
section = "app_features"
```

With that table, `app_feature` is added while `minor`, `patch`, `fix`, and every other built-in type still resolve. To narrow the vocabulary for one target, use `excluded_changelog_types` on that package or group:

```toml
[package.core]
excluded_changelog_types = ["docs"]
```

Named `[changelog.outputs.<id>]` tables support:

| Field            | Meaning                                                                                             |
| ---------------- | --------------------------------------------------------------------------------------------------- |
| `stream`         | Stream to render; defaults to `default`                                                             |
| `targets`        | One or more configured package or group ids                                                         |
| `path`           | Destination template supporting `{{ path }}`, `{{ id }}`, and `{{ version }}`                       |
| `format`         | `monochange`, `keep_a_changelog`, `json`, or `text`                                                 |
| `mode`           | `append` for a cumulative Markdown changelog or `release` for a standalone current-release artifact |
| `initial_header` | Optional header for append mode; invalid with release mode                                          |

JSON and text outputs must use `mode = "release"`. The existing package/group changelog configuration is the implicit output named `default`; `[source.releases].changelog_output` selects which output becomes the hosted release body.

JSON release notes expose structured entry fields such as `summary`, `details_markdown`, `packages`, `change_type`, `bump`, `stream`, `style`, and `provenance`. They do not embed a pre-rendered Markdown entry. Text output is rendered from the same data without Markdown emphasis or link syntax, which keeps it readable in logs and shell pipelines.

Preview or export one configured artifact without preparing the release:

```bash
# stdout
monochange notes --output user --target app

# explicit file (relative paths resolve from the workspace root)
monochange notes --output user --target app --file artifacts/app-release-notes.json
```

`--output` selects the configured stream and format. It is required so automation cannot accidentally publish the wrong audience. Use `--target` when an output has more than one target. The command is read-only: it does not update versions, consume changesets, or write the output's configured `path`. Omitting `--file` (or passing `--file -`) writes to stdout, so ordinary shell redirection also works.

Use `[changelog.style]` to tune rendered release-note shape. `metadata_style` accepts `inline` (the default), `blockquote`, `plain`, or `omit`. The inline style renders owner, review request, and issue metadata as one `·`-separated paragraph; when a PR/MR link is available, commit links are omitted because the review link already identifies the change.

Routine entries use a compact bullet. Breaking entries and entries with migration guidance, code fences, or multiline details use an expanded heading and body. A package's own release notes omit the redundant package label; group and workspace notes keep package labels so readers can see what each entry affects.

One changeset can target several packages with different change types. monochange renders that changeset once, in the section with the lowest `priority`, and lists every package it targeted. Each package label carries a colored symbol for the bump that package received: `🔴` major, `🟠` minor, `🟢` patch, and `⚪` none. Set `package_bump_symbols = false` to omit the symbols.

Affected packages are metadata about a change, so they render as a `_Packages:_` line directly above the `_Owner:_` line rather than inside the heading. A package's own release notes omit the label entirely, because the document already identifies the package.

An expanded entry — a breaking change, or any change whose body contains a code block, a blank line, or migration guidance — puts the package line directly beneath its heading and above the explanation, so a reader learns what the change affects before reading it. A compact entry keeps the line beside the bullet text.

Built-in section headings are plain text, such as `Features` and `Fixes`. Configure custom `[changelog.sections.<id>].heading` values when a project deliberately wants emoji or other decoration.

```toml
[changelog.style]
# `inline` (default), `blockquote`, `plain`, or `omit`.
metadata_style = "inline"
# Prefix each package label with a colored bump symbol.
package_bump_symbols = true
# `inline` (default), `badge`, or `omit`.
package_label_style = "inline"
# `blank_line` (default), `thematic_break`, or `none`.
section_separator = "blank_line"
```

You can also customize release-note rendering with a workspace-wide `[changelog]` table plus per-package or per-group changelog overrides.

Supported template variables include:

| Variable                         | Meaning                                                               | Notes                                                                                                      |
| -------------------------------- | --------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------- |
| `{{ summary }}`                  | rendered release-note summary heading                                 | always available                                                                                           |
| `{{ details }}`                  | optional long-form details body                                       | omitted when the changeset has no details                                                                  |
| `{{ package }}`                  | owning package id for the rendered entry                              | useful in shared templates                                                                                 |
| `{{ version }}`                  | release version for the current target                                | package or group version                                                                                   |
| `{{ target_id }}`                | release target id                                                     | package id or group id                                                                                     |
| `{{ bump }}`                     | resolved bump severity                                                | `none`, `patch`, `minor`, or `major`                                                                       |
| `{{ type }}`                     | changeset note type                                                   | e.g. `feature`, `fix`, `security`; omitted when absent                                                     |
| `{{ context }}`                  | compact default metadata block                                        | preferred rendered block for human-readable notes                                                          |
| `{{ changeset_path }}`           | source `.changeset/*.md` path                                         | tracked in manifests and still available for custom templates, but not shown by default in `{{ context }}` |
| `{{ change_owner }}`             | plain-text hosted actor label                                         | usually something like `@ifiokjr`                                                                          |
| `{{ change_owner_link }}`        | markdown link to the hosted actor                                     | falls back to plain text when no URL is available                                                          |
| `{{ review_request }}`           | plain-text PR/MR label                                                | e.g. `PR #31` or `MR !42`                                                                                  |
| `{{ review_request_link }}`      | markdown link to the PR/MR                                            | falls back to plain text when no URL is available                                                          |
| `{{ introduced_commit }}`        | short SHA for the commit that first introduced the changeset          | plain text only                                                                                            |
| `{{ introduced_commit_link }}`   | markdown link to the introducing commit                               | preferred for changelog output                                                                             |
| `{{ last_updated_commit }}`      | short SHA for the most recent commit that changed the changeset       | only populated when different from `{{ introduced_commit }}`                                               |
| `{{ last_updated_commit_link }}` | markdown link to the most recent commit that changed the changeset    | only populated when different from `{{ introduced_commit }}`                                               |
| `{{ closed_issues }}`            | plain-text list of issues closed by the linked review request         | typically `#12, #18`                                                                                       |
| `{{ closed_issue_links }}`       | markdown links to issues closed by the linked review request          | preferred for changelog output                                                                             |
| `{{ related_issues }}`           | plain-text list of related issues that were referenced but not closed | host support may vary                                                                                      |
| `{{ related_issue_links }}`      | markdown links to related issues that were referenced but not closed  | host support may vary                                                                                      |

The `*_link` variants render markdown links when the hosting provider exposes URLs. By default `{{ context }}` renders the highest-value metadata for readers: owner, review request, introduced commit, last updated commit when different, and linked issues. It does not expose the transient `.changeset/*.md` path unless you explicitly reference `{{ changeset_path }}` in your template.

<!-- {/configurationPackageOverridesSnippet} -->

## Release values and version schemes

Release planning tracks one version axis: a `SemVer` identity. Two optional surfaces add a second number and a human-facing label.

### Version schemes

`[version_scheme.<id>]` renders a display label from calendar parts, release ordinals, and declared values. Reference one from a package with `display_version`:

```toml
[version_scheme.calver]
template = "{{ year }}.{{ month_padded }}.{{ release_of_month }}"

[package.app]
display_version = "calver"
```

Template variables:

| Group    | Variables                                                                       |
| -------- | ------------------------------------------------------------------------------- |
| Identity | `major`, `minor`, `patch`, `version`, `identity`, `prerelease`                  |
| Calendar | `year`, `year_short`, `month`, `month_padded`, `quarter`, `day`, `date`, `time` |
| Ordinals | `release_of_month`, `release_of_quarter`, `release_of_year`                     |
| Declared | every `[package.<id>.values.<id>]` id, plus `label`                             |

Ordinals chain from the previous release record and restart at `1` in a new month, quarter, or year. Values and labels are frozen into the release record, so re-rendering a historical release always produces the same string.

### Declared values

`[package.<id>.values.<id>]` declares a value that becomes a template variable. Every declaration names exactly one source.

```toml
# A stamped counter in a file you create and commit.
[package.app.values.build]
file = "build.json" # { "build": 0 }
field = "build" # dot-separated paths are supported
on_release = "increment" # or { add = { amount = 10 } } or "none"
reset = "version" # "version" for iOS trains, "never" for Play/macOS

[package.app.values.artifact]
hash = "artifacts/app.aab" # sha256 over a file
encoding = "base36" # hex | base32 | base36 | digits
length = 8

[package.app.values.run]
env = "GITHUB_RUN_NUMBER"

[package.app.values.rev]
git = "commit_count" # or short_hash

[package.app.values.when]
timestamp = "commit" # or now
```

| Source                             | Stamped | Ordering guarantee       |
| ---------------------------------- | ------- | ------------------------ |
| `file` + `field` with `on_release` | yes     | monotonic within `reset` |
| `hash`                             | no      | none — an identifier     |
| `env`                              | no      | none                     |
| `git`                              | no      | depends on the git value |
| `timestamp`                        | no      | none                     |

Only stamped counters and ordinals are monotonic. A hash-derived value is valid in a display label, but must not be relied on for ordering; monochange treats a scheme that uses one as non-monotonic rather than pretending otherwise.

### Counter files

Counter files are yours to create and commit. monochange reads the declared field and rewrites only that value, preserving the surrounding formatting and comments:

```json
{ "build": 0 }
```

The first stamped release writes `1`. A missing file, a missing field, or a non-integer value is a blocking error naming the path, field, and expected shape:

```text
counter file `build.json` does not exist; create it with its starting value, for example {"build": 0}
```

Adopting monochange in a repository whose app already has a production build number means creating the file once with the current value.

`reset = "version"` restarts the counter when the identity version changes, which is Apple's release-train rule for iOS build numbers. `reset = "never"` is the Google Play and macOS rule: the value only ever increases.

Re-running `prepare-release` for a version that already has a release record reuses the frozen values instead of stamping counters again, so a repeated run never double-increments.

With [frozen release cuts](./16-frozen-release-cuts.md), the counter is stamped on the release branch. A release that is cut before the sync reaches `main` continues from the values in the published release records, and the sync writes them to the counter file on `main`.

## CI gatekeeper

The `[ci]` table configures `monochange ci decide`, the conditional CI gatekeeper. Job ids are the GitHub job ids (kebab-case strings), and `[ci.jobs.<id>]` declares what each job builds and how strictly it is gated:

```toml
[ci]
default = "run" # "run" | "skip" — what a job does unless monochange decides otherwise (default: "run")
rigor = "balanced" # "lenient" | "balanced" | "strict" | "pedantic" (default: "balanced")
model = "off" # "off" (graph only, default), "account" (monochange.dev, reserved), or [ci.model]

# Optional external model provider:
# [ci.model]
# provider = "openrouter" # opencode-go | opencode-go-decision | openrouter | cloudflare | jev | openai-compatible
# name = "deepseek/deepseek-v4.1-flash" # optional model identifier
# api_key_env = "OPENROUTER_API_KEY" # optional env var holding the key
# url = "https://openrouter.ai/api/v1/chat/completions" # optional https:// endpoint override
#
# Optional per-rigor `noul` probability thresholds (valid only with provider = "opencode-go-decision"):
# [ci.model.thresholds]
# lenient = 0.70
# balanced = 0.50
# strict = 0.30
# pedantic = 0.05

[ci.run_everything] # whole-run triggers (`events`, `branches`, `paths`) + per-job `after_skips_on_main`
events = ["schedule", "workflow_dispatch"]
branches = ["release/*", "monochange/release/*", "refs/tags/v*"]
paths = ["Cargo.lock", "rust-toolchain.toml", ".github/workflows/**"]
after_skips_on_main = 5 # per job: forces only the job that hit the skip limit (does not set run-all=true)

[ci.ignore]
paths = [
	"**/*.md",
	"docs/**",
] # changes that never trigger a job on their own (unless rigor = "pedantic")

[ci.jobs.lint]
always = true

[ci.jobs.test-windows]
packages = [
	"leptoskit_windows",
	"gallery",
	"leptoskit_plugin_*",
] # roots the job builds; globs allowed
paths = ["crates/leptoskit_windows/android/**"] # non-package inputs

[ci.jobs.ios]
default = "skip" # overrides [ci].default
rigor = "strict" # overrides [ci].rigor
packages = ["leptoskit_ios", { name = "leptoskit", features = ["ios"] }]
paths = ["crates/leptoskit_ios/apple/**"]
```

Every key except the job tables is optional; the values above are the defaults.

### Defaults (`default`)

Each job has an effective default `D`: `[ci.jobs.<id>].default` if set, otherwise `[ci].default` (`"run"` by default).

| Value  | Intended for                                             | When model is off, unavailable, fails, or omits the job (`M = none`) | When the gate fails (`--on-error run-all`)                         |
| ------ | -------------------------------------------------------- | -------------------------------------------------------------------- | ------------------------------------------------------------------ |
| `run`  | Required and fast checks that should fail open           | Follows the workspace dependency graph verdict (`G`)                 | Written as `true` (fails open)                                     |
| `skip` | Expensive or platform-specific jobs (e.g. iOS, full E2E) | Follows the workspace dependency graph verdict (`G`)                 | Stays `false` (default-skip jobs stay skipped when the gate fails) |

Jobs with `always = true` always run regardless of `default` (including on `--on-error run-all`).

### Rigor (`rigor`)

Each job has an effective rigor `R`: `[ci.jobs.<id>].rigor` if set, otherwise `[ci].rigor` (`"balanced"` by default).

Pull request labels of the form `ci:rigor:<level>` raise `R` using `lenient < balanced < strict < pedantic` — a label can only raise rigor and never lower it. On the `main` branch (`main`, `master`, `refs/heads/main`, `refs/heads/master`), `R` is floored at `strict` (`lenient` and `balanced` become `strict`; `strict` and `pedantic` stay as configured).

| Level      | Model guidance                                                               | `default = "run"` merge (`G` = graph, `M` = model) | `default = "skip"` merge (`G` = graph, `M` = model)                  | `[ci.ignore].paths`                                              |
| ---------- | ---------------------------------------------------------------------------- | -------------------------------------------------- | -------------------------------------------------------------------- | ---------------------------------------------------------------- |
| `lenient`  | Run only when the change clearly affects what the job tests; prefer skipping | `M` when present, else `G`                         | `M == run` when present, else `G`                                    | Applied                                                          |
| `balanced` | Run when the change is likely to affect it                                   | `M` when present, else `G`                         | `M == run` when present, else `G`                                    | Applied                                                          |
| `strict`   | Run whenever it could plausibly be affected; when unsure, run                | `G \|\| M == run` (`G` when `M` is none)           | `M == run` (or `G` when `M` is none); unowned files cannot be vetoed | Applied                                                          |
| `pedantic` | Run unless the change certainly cannot affect it                             | `G \|\| M == run` (`G` when `M` is none)           | `M == run` (or `G` when `M` is none); unowned files cannot be vetoed | Not applied (ignored files count as unowned changes feeding `G`) |

> [!NOTE]
> Under `pedantic`, `[ci.ignore].paths` is disabled and the model cannot veto a run caused by an unowned changed file. As a result, a root `README.md` typo or a changeset-only PR (`.changeset/*.md`) becomes an unowned change and runs **every** model-governed job (including `default = "skip"` jobs) that has no package root or `paths` glob claiming that file — even if the model votes `skip`. Use `pedantic` when you explicitly want ignored/unowned edits to trigger full verification.

### Feature-aware job roots

A bare string root conservatively follows every dependency edge, optional ones included. That overshoots for facade crates: when one crate optionally depends on half the workspace, a job that only runs `cargo check -p facade --no-default-features` would trigger on almost any change. A table entry pins the exact feature selection the job builds, and only the dependencies that selection actually activates run the job:

```toml
[ci.jobs.nightly]
packages = [
	"leptoskit_rpc", # string = all features (conservative, unchanged)
	{ name = "leptoskit", features = ["nightly", "leptos"] }, # default features + these
	{ name = "leptoskit_use", default_features = false }, # no default features
	{ name = "leptoskit", all_features = true }, # same as the string form
]
```

Keys: `name` (required; globs allowed but must keep the all-features form), `features` (default `[]`), `default_features` (default `true`), and `all_features` (default `false`; setting it together with `features` or `default_features` is a configuration error). List the crate once per way the job builds it — the union of every selection decides.

Resolution mirrors cargo: optional dependencies count only when the selection activates them, `dep:name`, `name/feat`, and `name?/feat` feature syntax is expanded transitively, features reaching a crate through different paths are unioned, the root's normal, build, and dev edges all count (the job compiles the root's tests) while transitive dependencies contribute only normal and build edges, and target-specific edges are kept. A feature name the package does not define falls back to all-features for that root with a warning in the decision reason — unknown must mean run, never skip.

### Run everything (`[ci.run_everything]`)

`[ci.run_everything]` configures whole-run overrides plus a per-job skip limit on `main`:

- **Whole-run triggers** (rule 1 — force **every** job to run, including `default = "skip"` jobs, and set the `run-all` GitHub output to `true`):
  - `events`: workflow event names (default `["schedule", "workflow_dispatch"]`)
  - `branches`: branch names or full refs, with globs (default `["release/*", "monochange/release/*", "refs/tags/v*"]`)
  - `paths`: file globs whose changes force a full run (default `["Cargo.lock", "rust-toolchain.toml", ".github/workflows/**"]`)
  - commit messages containing `[ci:full]` / `[full ci]`, PR labels carrying an unconditional marker, or passing `--unconditional`
- **Per-job skip limit** (`after_skips_on_main`, default `5`): tracked per job in `.monochange/ci-memory.json` (`consecutive_skips_on_main`; ledgers without counters start at `0`). When a single job has been skipped `N` consecutive times on `main`, the next push to `main` forces **only that job** to run. It is not a whole-run trigger and does **not** set `run-all=true`; other jobs still follow their own rules.

Every decision record (both `monochange ci decide --format json` and the `.monochange/ci-memory.json` ledger returned by `monochange ci history`) also records `would_run`: the verdict from rules 2–6 evaluated using the **configured job or repo rigor** (what a pull request without labels gets), ignoring rule 1, per-job `after_skips_on_main`, PR `ci:rigor:<level>` labels, and the `main`-branch `strict` floor. Rule 6 (bypassing `[ci.ignore].paths` under `pedantic`) follows the configured rigor for `would_run` as well.

- Because `would_run` drops rule 1, `after_skips_on_main`, rigor labels, and the `main` floor, `would_run` can differ from `run` whenever any of those changed the outcome.
- There is still at most **one** model call per `decide` run. When a whole-run rule-1 trigger applies, the prompt sends each job's **configured** rigor (since the model verdict is used only for `would_run`); otherwise it sends each job's **effective** rigor, and `would_run` reuses that verdict. A model failure falls back to `M = none` and never fails the gate or changes `run`.
- `monochange ci verify` uses `would_run` (not `run`) to detect false negatives — including when the caller passes `--prior-decision y` (as `monochange/actions/ci` does from `decisions`) and the ledger has an exact commit match for that job with `would_run == false`. A repository running everything on `main` (for example via `[ci.run_everything] branches = ["main"]`) therefore still closes the learning loop when a job fails on `main` while `would_run` was `false`.
- The `decisions` GitHub Actions output is unchanged and always reflects `run`.

### Decision semantics

`monochange ci decide` evaluates each job in this order (`G` = workspace graph verdict, `M` = model verdict `run | skip | none`, `D` = effective default, `R` = effective rigor):

1. **Whole-run context & per-job skip limit** (`[ci.run_everything]`) — matching `events`, `branches`, `paths`, `[ci:full]` commit messages, unconditional labels, or `--unconditional` runs **every** job regardless of `D` and sets `run-all=true`; per-job `after_skips_on_main` runs only the job at the limit without setting `run-all=true`.
2. **`always = true`** runs the job.
3. **Learned rules** (from `monochange ci verify` false negatives) run the job.
4. **`default = "run"`**:
   - `M` is `none` (model off, `model = "account"`, timeout, provider failure, unreadable reply, or job omitted) → `G`.
   - `M` is `run` → run.
   - `M` is `skip`: `lenient` and `balanced` keep the model veto (skip); `strict` and `pedantic` follow `G` (the model cannot veto a graph run, whether caused by a package dependency, job path, or unowned file).
5. **`default = "skip"`**:
   - `M` is `none` (model off, `model = "account"`, timeout, provider failure, unreadable reply, or job omitted) → `G`.
   - `M` is `run` → run.
   - `M` is `skip`: `lenient` and `balanced` keep the model veto (skip); `strict` and `pedantic` overrule the model's skip whenever the graph context contains any unowned changed file (even if the job was also matched by a package dependency first), while still allowing the model to veto dependency-only or job-path-only runs.
6. **Pedantic ignore bypass** — when `R == pedantic`, `[ci.ignore].paths` is not applied, so ignored files such as a root `README.md` typo or a changeset-only `.changeset/*.md` change become unowned changes (unless owned by a package root or claimed by a job's `paths`), running every model-governed job and preventing the model from vetoing them.

The deterministic graph verdict `G` runs a job when a changed file is owned by a configured root package or its transitive dependencies (`cargo metadata --format-version 1 --no-deps --offline`, plus manifest discovery for other ecosystems), when a file matches the job's `paths` (which wins over `[ci.ignore].paths`), or when an unowned file outside `[ci.ignore].paths` changed. A `--job` id absent from `[ci.jobs]` gets `G = run` with `no ci rule for <id>` plus a warning. With no `--job`, `decide` evaluates every configured job. Every decision reason records the effective default, effective rigor, model verdict, any model-skip overrule reason (naming the unowned changed file(s) or `default = "run"` graph rule), and graph verdict (for example: `default skip, rigor strict: model said run (…); graph: run (…)`).

### Models and providers

- `model = "off"` (the default) uses only the deterministic workspace dependency graph (`M = none`).
- `model = "account"` is reserved for `monochange.dev` account-managed models; this CLI version parses it and treats `M` as `none` with the reason `model = "account" needs monochange.dev (not yet supported by this CLI version)`.
- `[ci.model]` configures an external provider (`opencode-go`, `opencode-go-decision`, `openrouter`, `cloudflare`, `jev`, or `openai-compatible`) with optional `name`, `api_key_env`, and `url`. The `opencode-go` preset defaults to `https://opencode.ai/inference/go/openai/v1/chat/completions`, defaults to model `deepseek-v4.1-flash` (also the default for `openai-compatible`), and sends a random UUID v4 `x-opencode-session` header per `decide` invocation (including when the URL is overridden). The `openrouter` preset defaults to model `deepseek/deepseek-v4.1-flash` and adds `"provider": {"sort": "throughput"}` and `"reasoning": {"effort": "low"}` to its chat-completions request body (other presets send the standard payload unchanged). `[ci.model].url` must use `https://` (this restriction applies only to `[ci.model].url` in `monochange.toml`, not to `--api-url` or provider URL environment variables). External chat providers receive **one** request per `decide` run covering every job (including each job's `default`, `rigor`, graph verdict, and reason) and reply with `{"<job>": {"run": bool, "reason": string}}`. Provider errors (including a bounded, key-redacted, single-line excerpt of non-2xx response bodies) or omitted jobs produce `M = none`. A model call can take up to 60 s (with a 5 s connect timeout) before the gate times out and falls back to `M = none`, so set the gate job's `timeout-minutes` accordingly.

> [!WARNING]
> Never run `monochange ci decide` with a model API key in the environment on `pull_request_target`, or on any workflow that checks out untrusted repository configuration. `[ci.model].url` and `[ci.model].api_key_env` are read from `monochange.toml`, so an untrusted PR could point `url` at an attacker-controlled HTTPS endpoint and pick any secret environment variable name via `api_key_env`.

#### OpenCode Go System One (`opencode-go-decision`)

`provider = "opencode-go-decision"` queries OpenCode Go's System One decision endpoint (`https://opencode.ai/inference/go/systemone/v1/systemone`), returning per-job `noul` probabilities instead of free-form chat JSON:

```toml
[ci.model]
provider = "opencode-go-decision"
name = "gpt-6-luna-decision" # optional; default "gpt-6-luna-decision" ("gemini-decision-1" is also available)
# api_key_env = "OPENCODE_GO_API_KEY" # optional; defaults to OPENCODE_GO_API_KEY only
# url = "https://opencode.ai/inference/go/systemone/v1/systemone" # optional https:// override

[ci.model.thresholds] # optional; any subset of rigors may be overridden
lenient = 0.70
balanced = 0.50
strict = 0.30
pedantic = 0.05
```

- **Endpoint & authentication:** Override the default endpoint with `[ci.model].url`, `--api-url`, or `OPENCODE_GO_DECISION_API_URL` (kept separate from the chat provider's `OPENCODE_GO_API_URL`). Authentication reads `OPENCODE_GO_API_KEY` only (no `OPENCODE_API_KEY` fallback) unless `[ci.model].api_key_env` overrides the variable name.
- **Request shape:** Each `decide` run sends one `POST` with `User-Agent: monochange-ci/1.0` and no `x-opencode-session` header. `state` carries names only (changed file paths, affected workspace packages, recent history, and per-job graph verdicts — never diffs or source contents), and `questions` asks one self-contained `noul` yes/no question per queried job (excluding `always = true` and learned-rule jobs).
- **Thresholds & fallback:** A valid `noul` probability runs the job when `noul >= threshold[rigor]` (exact ties run). The built-in thresholds (`0.70` / `0.50` / `0.30` / `0.05`) are calibrated so balanced, strict, and pedantic modes prioritize catching must-run jobs. Pin `[ci.model.thresholds]` if you need fixed behaviour, and prefer the default model `gpt-6-luna-decision` (`gemini-decision-1` is also available). Thresholds in `[ci.model.thresholds]` are decimals in `0.0` to `1.0` converted by rounding to the nearest basis point (`0..=10000`) during validation, the merged result must satisfy `pedantic <= strict <= balanced <= lenient`, and `[ci.model.thresholds]` is rejected on any other provider. Missing, non-numeric, non-finite, wrong-type, or out-of-range `noul` answers leave only that job out so it falls back to the workspace graph without affecting valid siblings; a malformed top-level response fails the provider phase and falls back to the graph for every job.

> [!WARNING]
> **Data retention for `opencode-go-decision`:** These models are not zero-data-retention: OpenCode's model catalog marks them `zdr: false`. OpenCode's documentation doesn't list a retention period for the decision models themselves; the underlying providers' abuse-monitoring retention for the base models is up to 30 days (OpenAI) and up to 55 days (Google). Changed file paths, package names and job names are sent to OpenCode. Check OpenCode's current privacy documentation ([OpenCode Go docs](https://opencode.ai/v2/docs/console/go/)) before enabling this provider.

### GitHub Actions outputs

`--format github-outputs` writes exactly three keys to `$GITHUB_OUTPUT` (or stdout when the variable is unset):

```text
decisions={"ios":false,"test-windows":true}
affected-packages=["gallery","ws_support"]
run-all=false
```

`run-all` is `true` **only** under a whole-run rule-1 trigger (not for per-job `after_skips_on_main`). Gate each downstream job with the `if:` expression matching its effective default:

- **`default = "run"` and `always = true` jobs** (fail open when the gate fails):

  ```yaml
  test-windows:
    needs: gate
    if: >-
      !cancelled()
      && (needs.gate.result != 'success' || needs.gate.outputs.run-all == 'true' || fromJSON(needs.gate.outputs.decisions)['test-windows'])
  ```

- **`default = "skip"` jobs** (stay skipped when the gate fails):

  ```yaml
  ios:
    needs: gate
    if: >-
      !cancelled()
      && needs.gate.result == 'success'
      && fromJSON(needs.gate.outputs.decisions)['ios']
  ```

The `!cancelled()` status-check function is required because GitHub implicitly wraps any job `if:` without one in `success() && (...)`. A failure to write `$GITHUB_OUTPUT` fails the command instead of silently dropping the outputs.

### Failing safe with `--on-error run-all`

GitHub **skips** every job that needs a failed gate, and a skipped required check counts as passing — so a broken gate would let a PR merge without required checks. The recommended gate runs `decide` with `--on-error run-all`:

```yaml
jobs:
  gate:
    runs-on: ubuntu-latest
    outputs:
      decisions: ${{ steps.gate.outputs.decisions }}
      run-all: ${{ steps.gate.outputs.run-all }}
    steps:
      - uses: actions/checkout@v5
        with:
          fetch-depth: 0
      - name: Decide which jobs run
        id: gate
        run: monochange ci decide --format github-outputs --on-error run-all
  test-windows:
    needs: gate
    if: >-
      !cancelled()
      && (needs.gate.result != 'success' || needs.gate.outputs.run-all == 'true' || fromJSON(needs.gate.outputs.decisions)['test-windows'])
  ios:
    needs: gate
    if: >-
      !cancelled()
      && needs.gate.result == 'success'
      && fromJSON(needs.gate.outputs.decisions)['ios']
```

`--on-error` controls what happens after argument parsing fails:

- `fail` (the default) exits non-zero with the error.
- `run-all` prints the error to stderr as an escaped GitHub annotation (`::error title=monochange ci decide::…`, escaping `%`, `\r`, and `\n`) plus a fallback notice on stderr (`default-skip jobs will be skipped`):
  - If `monochange.toml` itself cannot be loaded or parsed, `decide` exits **non-zero** even under `--on-error run-all`, so `default = "run"` jobs fail open via `needs.<gate>.result != 'success'` while `default = "skip"` jobs stay skipped.
  - If config loaded and a later step fails (for example `cargo metadata`), `decide` writes `decisions` with every `default = "run"` and `always = true` job set to `true` and every `default = "skip"` job set to `false`, sets `affected-packages=[]` and `run-all=false`, keeps `--format json` stdout valid JSON, and exits 0. Default-skip jobs stay skipped when the gate fails.

If even the fallback write fails, the command exits non-zero.

### `monochange ci check`

`monochange ci check [--workflow <path>]...` validates `[ci]` configuration and exits non-zero listing every problem: an unknown root package, a package glob matching zero workspace packages, a path glob matching zero tracked files, a job with none of `packages`/`paths`/`always`, and a job id that is not kebab-case. With `--workflow`, the workflow text is scanned for `fromJSON(needs.<id>.outputs.decisions)['<job>']` and `...decisions).<job>` references, reporting unconfigured or unreferenced jobs and validating each job's `if:` expression against its effective default:

- `default = "run"` and `always = true` jobs must match `!cancelled() && (needs.<gate>.result != 'success' || needs.<gate>.outputs.run-all == 'true' || fromJSON(needs.<gate>.outputs.decisions)['<id>'])`.
- `default = "skip"` jobs must match `!cancelled() && needs.<gate>.result == 'success' && fromJSON(needs.<gate>.outputs.decisions)['<id>']`.

Errors print the exact expected expression. Comments, `env:` values, and `run:` scripts are ignored. See [Conditional CI gatekeeper](./17-ci-gatekeeper.md) for end-to-end walkthroughs, analytics, and closed-loop verification.

## Package references

<!-- {=configurationPackageReferenceRules} -->

Package references in changesets and CLI commands should use configured ids.

Prefer package ids when a leaf package changed. That keeps the authored change as specific as possible, and monochange will still propagate bumps to dependents and synchronize any configured groups automatically.

Use a group id only when the change is intentionally owned by the whole group and should read that way in release output.

<!-- {/configurationPackageReferenceRules} -->

## Current status

<!-- {=configurationCurrentStatus} -->

Implementation notes:

- `[defaults].include_private` controls release planning for private packages; `monochange discover` still inventories private packages so dependency edges stay visible.
- `[ecosystems.<name>].enabled`, `.roots`, and `.exclude` actively filter workspace discovery (`monochange discover`). `[ecosystems.<name>.auto_discover].include` and `.exclude` select which discovered packages are automatically registered in the resolved configuration shown by `monochange config`; explicit `[package.*]` entries always remain registered. Verify ownership with `monochange config --format json`.
- `[defaults].strict_version_conflicts` controls conflicting explicit `version` entries across changesets. The default warns and picks the highest; setting it to `true` fails planning instead.
- Source automation reads `[source]`, provider release settings under `[source.releases]`, pull request settings under `[source.pull_requests]`, and affected-package policy under `[changesets.affected]`. GitHub is the default provider.
- Live GitHub release and release-request publishing uses `octocrab` with `GITHUB_TOKEN` or `GH_TOKEN`, falling back to `gh auth token` when neither variable is set. GitLab, Gitea, and Forgejo use direct HTTP APIs.
- Local release-request publishing uses `git` for branch, commit, and push operations before provider API updates when not in dry-run mode. Set `commit_backend = "hosted"` / `backend = "hosted"` (or `MONOCHANGE_RELEASE_BACKEND=hosted`) to use the monochange GitHub App backend via OIDC.
- Changeset policy evaluation (`monochange affected` / `monochange step affected-packages`) reads `[changesets.affected]`, `--changed-paths` (or `--from <ref>`), and optional `--label` inputs.
- Supported `[[cli.<command>.steps]]` types are `Config`, `Validate`, `Discover`, `DisplayVersions`, `CreateChangeFile`, `PrepareRelease`, `CommitRelease`, `VerifyReleaseBranch`, `PublishRelease`, `PlaceholderPublish`, `PublishPackages`, `PlanPublishRateLimits`, `OpenReleaseRequest`, `CommentReleasedIssues`, `AffectedPackages`, `DiagnoseChangesets`, `RetargetRelease`, `ReleaseRecord`, `PublishReadiness`, `TagRelease`, `SyncRelease`, `OpenSyncRequest`, and `Command`.
- See the [CLI step reference](../reference/cli-steps/00-index.md) for per-step guidance, prerequisites, and composition examples.

<!-- {/configurationCurrentStatus} -->

## Validation

Run:

```bash
monochange step validate
```

`monochange step validate` validates:

- package and group declarations
- manifest presence for each package type
- group membership rules
- `versioned_files` structural rules (type/format/regex conflicts, required format fields, capture groups)
- `versioned_files` content checks: file existence, version field readability, regex pattern matching
- `.changeset/*.md` targets and overlap rules
- Cargo workspace version-group constraints
- `[source]` url scheme security (`https://` required)
