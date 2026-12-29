<!-- {@tagBaselinePolicy} -->

Tag baselines use the highest semantic version among repository tags that match the release owner's `version_format`. Selection does not require the tag's commit to be reachable from the current branch.

<!-- {/tagBaselinePolicy} -->

<!-- {@discoverySupportedSources} -->

- Cargo workspaces and standalone crates (`Cargo.toml`)
- npm, pnpm, Yarn, and Bun workspaces plus standalone `package.json` packages
- Dart and Flutter workspaces plus standalone `pubspec.yaml` packages
- Python uv workspaces, Poetry projects, and standalone `pyproject.toml` packages
- Go modules (`go.mod`)
- Swift packages (`Package.swift`)
- CocoaPods podspecs (`.podspec`, `.podspec.json`)
- Gradle projects (`gradle.properties` with `VERSION_NAME`)
- Configured GitHub Actions packages (`action.yml` / `action.yaml`)

<!-- {/discoverySupportedSources} -->

<!-- {@discoveryKeyBehaviors} -->

- native workspace globs are expanded by each ecosystem adapter
- dependency names are normalized into one graph
- package ids and manifest paths in CLI output are rendered relative to the repository root for deterministic automation
- gitignored paths and nested git worktrees are skipped during discovery
- `[ecosystems.<name>]` `enabled = false`, `roots`, and `exclude` actively filter discovered packages
- version-group assignments are attached after discovery
- unmatched group members (declared in config but not found during discovery) produce warnings
- unresolvable group members (invalid package ids in `group.packages`) produce errors during configuration loading

<!-- {/discoveryKeyBehaviors} -->

<!-- {@initProviderFeature} -->

The `--provider` flag supports `github`, `gitlab`, and `gitea`. When provided, `monochange init`:

1. **Configures the `[source]` section** - adds provider-specific settings for releases and pull/merge requests
2. **Keeps workflows optional** - writes no `[cli.*]` command definitions; use built-in commands or add custom workflows separately
3. **Creates workflow files** (GitHub only) - writes `.github/workflows/release.yml` and `.github/workflows/changeset-policy.yml`
4. **Auto-detects owner/repo** - parses `git remote get-url origin` to pre-populate `[source]`

Example generated configuration with `--provider github`:

```toml
[source]
provider = "github"
owner = "ifiokjr" # auto-detected from git remote
repo = "monochange" # auto-detected from git remote

[source.releases]
enabled = true
source = "monochange"
changelog_output = "default"
branches = ["main"]
enforce_for_tags = true
enforce_for_publish = true
enforce_for_commit = false
changeset_context_timeout_seconds = 120

[source.pull_requests]
enabled = true
branch_prefix = "monochange/release"
base = "main"
title = "chore(release): prepare release"
labels = ["release", "automated"]
auto_merge = false
body_style = "full"
```

The GitHub Actions workflows enable:

- **Release automation** - `release.yml` refreshes the release PR on normal `main` pushes, then tags and publishes when the merged release commit lands on `main`
- **Changeset policy enforcement** - `changeset-policy.yml` validates PRs have required changeset coverage

For GitLab and Gitea, the `[source]` section is configured but workflows are not generated (use their respective CI configuration files).

<!-- {/initProviderFeature} -->

<!-- {@initProviderQuickStart} -->

```bash
# Initialize with GitHub automation pre-configured
monochange init --provider github

# The generated monochange.toml includes:
# - [source] section with GitHub releases and pull request settings
# - No [cli.*] commands; built-in commands are immediately available
# - GitHub Actions workflows in .github/workflows/
```

This single command generates:

1. **Complete source configuration** - `[source]`, `[source.releases]`, and `[source.pull_requests]` sections
2. **Built-in workflow steps** - use `monochange step commit-release` or `monochange step open-release-request`; add `[cli.*]` workflows only when customization is needed
3. **GitHub Actions workflows** - `release.yml` and `changeset-policy.yml` for CI/CD
4. **Auto-detected repository info** - parses your git remote to pre-fill owner and repo

<!-- {/initProviderQuickStart} -->

<!-- {@configurationDefaultsSnippet} -->
{% raw %}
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
{% endraw %}
<!-- {/configurationDefaultsSnippet} -->

<!-- {@configurationVersionGroupsSnippet} -->
{% raw %}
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
{% endraw %}
<!-- {/configurationVersionGroupsSnippet} -->

<!-- {@configurationRegexVersionedFilesSnippet} -->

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

<!-- {@configurationPackageOverridesSnippet} -->
{% raw %}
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
{% endraw %}
<!-- {/configurationPackageOverridesSnippet} -->

<!-- {@configurationBumpPropagationSnippet} -->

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

<!-- {@releaseBumpPropagationReadme} -->

Dependency-driven version bumps are declarative too. Packages and groups declare what their own changes mean for dependents with `bump_propagation`: `"inherit"` matches the source's bump (optionally clamped by `bump_propagation_max`), and fixed severities (`none`/`patch`/`minor`/`major`) act as floors. Resolution is most-specific-first (package beats group beats defaults), so a breaking change in one core package can reach every dependent without hand-authoring a dependent bump.

<!-- {/releaseBumpPropagationReadme} -->

<!-- {@configurationWorkflowsSnippet} -->
{% raw %}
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
{% endraw %}
<!-- {/configurationWorkflowsSnippet} -->

<!-- {@configurationWorkflowVariables} -->
{% raw %}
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
{% endraw %}
<!-- {/configurationWorkflowVariables} -->

<!-- {@configurationGitHubSnippet} -->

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

<!-- {@configurationReleaseCohortsSnippet} -->
{% raw %}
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
{% endraw %}
<!-- {/configurationReleaseCohortsSnippet} -->

<!-- {@releaseCohortBumpPolicies} -->

| Policy                | When a dependency in another cohort is released                                                                                                                                                              |
| --------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `"handoff"` (default) | Adds a `.changeset/handoff-<hash>.md` patch changeset for the dependent packages, and updates their dependency constraints when those exclude the new version. The `default` cohort always uses this policy. |
| `"ignore"`            | Leaves the cohort alone, and warns when one of its dependency constraints excludes the new version.                                                                                                          |
| `"error"`             | Stops the other cohort's release before anything is written, and names each blocked dependency.                                                                                                              |

<!-- {/releaseCohortBumpPolicies} -->

<!-- {@configurationReleaseCohortsDetails} -->
{% raw %}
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
{% endraw %}
<!-- {/configurationReleaseCohortsDetails} -->

<!-- {@releaseCohortConcurrency} -->
{% raw %}
Give every job that writes a cohort's release branches the same [concurrency group](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#concurrency), one group per cohort. Give the sync job one group for the whole repository, because every cohort's sync writes the same branch:

| Job                                                      | Group              | `queue` | Why                                                                                                                |
| -------------------------------------------------------- | ------------------ | ------- | ------------------------------------------------------------------------------------------------------------------ |
| Prepare the cut, update its banner, `/refresh`           | `release-<cohort>` | `max`   | Rebuilds the release branches of this cohort. A dropped job loses a `/refresh`.                                    |
| Tag and publish after the release pull request is merged | `release-<cohort>` | `max`   | Same group as above, so a new cut waits for the tag. A dropped job leaves a release unpublished.                   |
| Open the sync pull request                               | `sync-release`     | default | One branch for all cohorts. A newer run may replace a waiting one, because each run syncs every published release. |

For example, `release-${{ matrix.cohort }}` in a matrix job. Without cohorts, use one `release` group for the first two jobs.

- **A waiting job can be cancelled even with `cancel-in-progress: false`.** That setting only protects the job that is running. GitHub keeps one waiting job per group by default, and a third job cancels the waiting one. With one group for all cohorts, a banner update for the frontend can cancel the backend's waiting publish job. `queue: max` keeps up to 100 waiting jobs. It cannot be combined with `cancel-in-progress: true`.
- **Group names are shared by all workflows in the repository** and ignore case. The jobs may be in different files, as long as the names match. A workflow that uses `sync-release` for something else would block the sync.
- **Set `concurrency` on the job, not on the workflow.** At the workflow level, one group covers every job of the run, and `matrix` and `needs` are not available there.
- **Keep the shared group although monochange protects a merged cut.** Between the merge and the tag, a scheduled or push-triggered run is skipped, and nothing cuts the changes it was started for until the next run. With the group, the run waits for the tag instead. CLI versions without this check can still overwrite the merged release, and the hosted backend can if the pull request is merged during its last request.
- **Tag first in the publish job,** before readiness checks and publishing. This cohort's new cuts are skipped until the tag exists, so a later step that fails must not hold it back.
{% endraw %}
<!-- {/releaseCohortConcurrency} -->

<!-- {@configurationEcosystemSettingsSnippet} -->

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

<!-- {@pythonLockfileCommandInference} -->

For Python projects, monochange infers package-manager commands instead of mutating lockfiles directly: `uv.lock` uses `uv lock`, and `poetry.lock` uses `poetry lock`. Poetry 2 preserves existing locked versions by default; its removed `--no-update` option must not be added. Unknown Python lockfile names are skipped rather than guessed.

<!-- {/pythonLockfileCommandInference} -->

<!-- {@configurationPackageReferenceRules} -->

Package references in changesets and CLI commands should use configured ids.

Prefer package ids when a leaf package changed. That keeps the authored change as specific as possible, and monochange will still propagate bumps to dependents and synchronize any configured groups automatically.

Use a group id only when the change is intentionally owned by the whole group and should read that way in release output.

<!-- {/configurationPackageReferenceRules} -->

<!-- {@configurationCurrentStatus} -->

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

<!-- {@versionGroupsExample} -->
{% raw %}
```toml
[package.sdk-core]
path = "cargo/sdk-core"
type = "cargo"

[package.web-sdk]
path = "packages/web-sdk"
type = "npm"

[group.sdk]
packages = ["sdk-core", "web-sdk"]
tag = true
release = true
version_format = "primary"
```

Groups can also use `version_format = "namespaced"` or a custom tag template such as `version_format = "{{ name }}/v{{ version }}"`. Custom formats support `{{ name }}`, `{{ version }}`, and `{{ ecosystem }}`, must include `{{ version }}`, and must render unique valid Git tag names.
{% endraw %}
<!-- {/versionGroupsExample} -->

<!-- {@versionGroupsBehavior} -->

- the highest required bump in the group wins
- every member in the group receives that bump
- one planned group version is calculated from the highest current member version
- the group owns outward release identity
- member package changelogs can still be updated individually
- group changelog and group `versioned_files` can also be updated
- grouped packages can use `empty_update_message` when their own changelog needs a version-only update with no direct notes
- dependents of newly synced members still receive propagated parent bumps
- unmatched members (not found during discovery) produce warnings; unresolvable members (invalid IDs) produce errors
- mismatched current versions produce warnings when `warn_on_group_mismatch = true`
- `changelog.include` filters the group's changelog file only; named release-note outputs and provider notes render complete release content for their selected stream/output

<!-- {/versionGroupsBehavior} -->

<!-- {@releaseChangesAddCommand} -->

```bash
monochange create --package sdk-core --bump minor --reason "public API addition"
monochange create --package sdk-core --bump patch --type security --reason "rotate signing keys" --details "Roll the signing key before the release window closes."
monochange create --package sdk-core --bump none --type docs --reason "clarify configuration options" --output .changeset/sdk-core-docs.md
monochange create --package sdk-core --bump major --version 2.0.0 --reason "break the public API" --output .changeset/sdk-core-major.md
```

Or use interactive mode to select packages, bumps, and options from a guided wizard:

```bash
monochange create -i
```

Interactive mode automatically prevents conflicting selections (a group and one of its members) and lets you pick per-package bumps and optional explicit versions. If your repository defines a `[cli.change]` workflow, `monochange run change` accepts the inputs configured there.

<!-- {/releaseChangesAddCommand} -->

<!-- {@releaseManualChangesetExample} -->

```markdown
---
sdk-core:
  bump: patch
  type: security
---

# rotate signing keys

Roll the signing key before the release window closes.
```

<!-- {/releaseManualChangesetExample} -->

<!-- {@releaseExplicitVersionChangesetExample} -->

Prefer the inline form: write a configured change type as the target value when its default bump is what you want (`sdk-core: docs` for a documentation-only change, `sdk-core: fix` for a patch fix). Use scalar bumps (`sdk-core: minor`) for plain bumps without a custom type. Use the object syntax only when you need to pin an exact version, combine `bump`, `version`, and `type`, specify `caused_by`, or override a type's default bump (for example `docs` with a `patch` bump):

```markdown
---
sdk-core:
  bump: major
  version: "2.0.0"
---

# promote to stable
```

When `version` is provided without `bump`, the bump is inferred from the current version. If the package belongs to a version group, the explicit version propagates to the whole group. Overriding a type's default bump is possible but should be avoided unless explicitly requested.

<!-- {/releaseExplicitVersionChangesetExample} -->

<!-- {@releasePlanningRules} -->
{% raw %}
- `monochange create` defaults `--bump` to `patch`; use `--bump none` with `--type` or `--version` when you want a type-only or version-only entry, and pass `--version` to pin an explicit release version
- markdown change files use package/group ids as the only top-level frontmatter keys, with scalar shorthand for `none`/`patch`/`minor`/`major` or configured change types, plus object syntax for `bump`, `version`, `type`, and `caused_by`
- when `version` is given without `bump`, the bump is inferred by comparing the current and target versions
- explicit versions from grouped members propagate to the group version; conflicts take the highest semver or fail when `defaults.strict_version_conflicts = true`
- prefer package ids over group ids in authored changesets when possible; direct package changes still propagate to dependents and synchronize configured groups
- optional change `type` values can route entries into custom changelog sections and audience streams, and configured types imply the desired semver bump via scalar shorthand
- `caused_by` references package or group ids and suppresses only the matching dependency-propagation records; declare `caused_by` in frontmatter object syntax or via the `monochange_change` MCP tool
- `monochange create` can write to a deterministic path with `--output ...`
- change templates support detailed multi-line release-note entries through `{{ details }}`, compact metadata blocks through `{{ context }}`, and fine-grained linked metadata like `{{ change_owner_link }}`, `{{ review_request_link }}`, and `{{ closed_issue_links }}`
- dependents resolve their propagation policy most-specific-first: `[package.<id>].bump_propagation` overrides `[group.<id>]`, which overrides `[defaults].bump_propagation`, falling back to `[defaults].parent_bump`; `inherit` matches the source's own severity (optionally clamped by `bump_propagation_max`) and fixed severities act as floors
- computed compatibility evidence can still escalate both the changed crate and its dependents when provider analysis produces it
- configured groups synchronize before final output is rendered
- release targets carry effective `tag`, `release`, and `version_format` metadata
- release-manifest JSON captures release targets, changelog payloads, authored changesets, linked changeset context metadata, changed files, and the synchronized release plan for downstream automation
- `PublishRelease` reuses the same structured release data to build provider release requests for grouped and package-owned releases
- `OpenReleaseRequest` reuses the same structured release data to render release-request summaries, branch names, and idempotent provider updates
- `CommentReleasedIssues` can use linked changeset context metadata to add follow-up comments to closed issues after a release is published
- `AffectedPackages` evaluates changed paths, skip labels, and changed `.changeset/*.md` files into reusable pass/skip/fail diagnostics and optional failure comments
- CLI text and JSON output render workspace paths relative to the repository root for stable snapshots and automation
{% endraw %}
<!-- {/releasePlanningRules} -->

<!-- {@releaseWorkflowBehavior} -->

Built-in commands such as `monochange preview`, `monochange prepare`, `monochange create`, `monochange next`, `monochange affected`, `monochange check`, and every `monochange step <name>` work out of the box with zero `[cli.*]` boilerplate. Add `[cli.<name>]` tables in `monochange.toml` (or run `monochange command` interactively) whenever you want named composite workflows that chain multiple steps, bind custom inputs, or run shell `Command` steps via `monochange run <name>`.

`monochange step validate` is the immutable built-in step command for normal preflight checks. Do not define `[cli.validate]` or `[cli.step]` in `monochange.toml`; those names are reserved for built-in commands.

Configured workflows such as `monochange run commit-release` or `monochange run release-pr` combine `PrepareRelease` with stateful steps like `CommitRelease` and `OpenReleaseRequest` into one repeatable command.

`PrepareRelease` behavior:

- reads `.changeset/*.md`
- computes one synchronized release plan from discovered change files
- updates native manifests, lockfiles, configured changelogs, named release-note outputs, and extra `versioned_files`
- renders changelog files through structured release notes using `monochange`, `keep_a_changelog`, `json`, or `text`
- groups release notes into default `Breaking changes`, `Features`, `Fixes`, and `Notes` sections, with package/group overrides available through changelog `types`, `sections`, and `streams`
- applies workspace-wide release-note templates from `[changelog].templates`
- refreshes the cached `.monochange/local/release-manifest.json` artifact during `PrepareRelease` for downstream automation
- feeds `PublishRelease`, `OpenReleaseRequest`, `CommitRelease`, and `CommentReleasedIssues` from the same prepared release state
- applies group-owned release identity for outward `tag`, `release`, and `version_format`
- deletes consumed change files only after a successful non-dry-run execution
- leaves the workspace untouched during `--dry-run` except for explicitly requested outputs such as a rendered release manifest or diff preview

A GitHub Actions check can enforce changeset policy directly using `monochange/actions`:

<!-- {/releaseWorkflowBehavior} -->

<!-- {@changesetPolicyGitHubActionWorkflow} -->
{% raw %}
```yaml
name: changeset-policy

on:
  pull_request:
    types:
      - opened
      - synchronize
      - reopened
      - labeled
      - unlabeled

concurrency:
  group: changeset-policy-${{ github.event.pull_request.number || github.ref }}
  cancel-in-progress: true

jobs:
  check:
    timeout-minutes: 15
    runs-on: ubuntu-latest
    permissions:
      contents: read
      pull-requests: write
    steps:
      - name: checkout repository
        uses: actions/checkout@v5
        with:
          fetch-depth: 0

      - name: enforce changeset policy
        uses: monochange/actions@v0
        with:
          name: changeset-policy
          github-token: ${{ secrets.GITHUB_TOKEN }}
```
{% endraw %}
<!-- {/changesetPolicyGitHubActionWorkflow} -->

<!-- {@githubAutomationOverview} -->

monochange keeps source-provider automation layered on top of the same `PrepareRelease` result used for normal release planning.

That means one set of `.changeset/*.md` inputs can drive all of these commands and automation flows consistently:

- `monochange step prepare-release --dry-run --format json` refreshes the cached manifest and shows the downstream automation payload
- `monochange step publish-release` previews or publishes provider releases from the structured release notes
- `monochange step open-release-request` previews or opens an idempotent provider release request; when `[source.pull_requests].verified_commits = true` and the step runs on GitHub Actions for the configured repository, the GitHub provider pushes a normal release branch commit as a fallback and then only moves the branch to a Git Database API replacement commit when GitHub reports that replacement as verified
- `monochange step affected-packages` evaluates pull-request changeset policy from CI-supplied changed paths and labels without requiring a config-defined wrapper command

<!-- {/githubAutomationOverview} -->

<!-- {@githubAutomationWorkflowCommands} -->

```bash
monochange step prepare-release --dry-run --format json
monochange step publish-release --dry-run --format json
monochange step open-release-request --dry-run --format json
monochange step affected-packages --format json --verify --changed-paths crates/monochange/src/lib.rs
```

<!-- {/githubAutomationWorkflowCommands} -->

<!-- {@githubAutomationReleaseConfigExample} -->
{% raw %}
```toml
[defaults.changelog]
path = "{{ path }}/changelog.md"
format = "keep_a_changelog"

[changelog]
templates = [
	"#### {{ summary }}\n\n{{ details }}\n\n{{ context }}",
	"#### {{ summary }}\n\n{{ context }}",
	"#### {{ summary }}\n\n{{ details }}",
	"- {{ summary }}",
]

[group.main.changelog]
path = "changelog.md"
format = "monochange"

[source]
provider = "github"
owner = "ifiokjr"
repo = "monochange"

[source.releases]
enabled = true
source = "monochange"
branches = ["main"]
enforce_for_tags = true
enforce_for_publish = true
enforce_for_commit = false
changeset_context_timeout_seconds = 120

[source.pull_requests]
enabled = true
branch_prefix = "monochange/release"
base = "main"
title = "chore(release): prepare release"
labels = ["release", "automated"]
auto_merge = false

[cli.publish-release]
help_text = "Prepare a release and publish provider releases"

[[cli.publish-release.inputs]]
name = "format"
type = "choice"
choices = ["text", "json", "json-min"]
default = "text"

[[cli.publish-release.steps]]
type = "PrepareRelease"
inputs = ["format"]

[[cli.publish-release.steps]]
type = "PublishRelease"

[[cli.publish-release.steps]]
type = "CommentReleasedIssues"

[cli.release-pr]
help_text = "Prepare a release and open or update a provider release request"

[[cli.release-pr.inputs]]
name = "format"
type = "choice"
choices = ["text", "json", "json-min"]
default = "text"

[[cli.release-pr.steps]]
type = "PrepareRelease"
inputs = ["format"]

[[cli.release-pr.steps]]
type = "OpenReleaseRequest"
inputs = ["format"]
```
{% endraw %}
<!-- {/githubAutomationReleaseConfigExample} -->

<!-- {@githubAutomationDogfoodNotes} -->

The monochange repository itself dogfoods this model by:

- declaring `[source]`, `[source.releases]`, and `[source.pull_requests]` in `monochange.toml`
- running a `changeset-policy` GitHub Actions workflow using `monochange step affected-packages`
- publishing the CLI npm packages from `.github/workflows/publish.yml` with the protected `publisher` environment and `id-token: write`, without `NODE_AUTH_TOKEN` or `NPM_TOKEN`

For monochange's own npm packages, register every package under the GitHub trusted-publishing context `monochange/monochange`, workflow file `publish.yml`, and environment `publisher` before the first tokenless publish:

- `@monochange/cli`
- `@monochange/cli-darwin-arm64`
- `@monochange/cli-darwin-x64`
- `@monochange/cli-linux-arm64-gnu`
- `@monochange/cli-linux-arm64-musl`
- `@monochange/cli-linux-x64-gnu`
- `@monochange/cli-linux-x64-musl`
- `@monochange/cli-win32-arm64-msvc`
- `@monochange/cli-win32-x64-msvc`

After publishing, verify npm provenance from the package page or with npm's provenance metadata for the released version. The expected publisher identity is the `publish.yml` workflow in `monochange/monochange`; a run that lacks npm trusted-publishing setup fails instead of falling back to a long-lived registry token.

<!-- {/githubAutomationDogfoodNotes} -->

<!-- {@assistantSkillBundleContents} -->

The bundled skill (`monochange skill`, `monochange skill read <topic>`, or `monochange skill install --dir <path>`) is organized in layers so assistants load only what they need:

- `SKILL.md`: concise entrypoint and topic router for agents
- `skills/reference.md`: end-to-end operational reference with examples
- `skills/readme.md`: index of focused topic guides
- `skills/adoption.md`: repository setup-depth questions and configuration patterns
- `skills/artifact-types.md`: matching changelog writing style to libraries, CLIs, apps, and services
- `skills/change-classification.md`: release-aware API and CLI surface classification and severity decisions
- `skills/changesets.md`: changeset authoring, multi-stream routing, and lifecycle rules
- `skills/changeset-guide.md`: practical authoring craft for high-signal release notes
- `skills/ci-gatekeeper.md`: conditional CI gating (`monochange ci`), rigor/default matrices, and verification loops
- `skills/commands.md`: complete built-in CLI command and step catalog
- `skills/configuration.md`: `monochange.toml` and `.monochange/overrides.toml` configuration reference
- `skills/ecosystems.md`: Cargo, npm/pnpm/Yarn/Bun, Dart/Flutter, Python, Go, Swift, CocoaPods, Gradle, and GitHub Actions behavior
- `skills/feedback.md`: product feedback SDKs (Web, React Native, Flutter), hosted iframe, and `@monochange/feedback-worker`
- `skills/linting.md`: `[lints]` presets, `monochange check`, autofixes, and scoped overrides
- `skills/mcp.md`: stdio MCP server (`monochange mcp`), all 12 tools, safety boundaries, and best practices
- `skills/multi-package-publishing.md`: monorepo tag, workflow, rate-limit, and package-boundary publishing patterns
- `skills/release-workflows.md`: rolling release PRs, frozen release cuts (`strategy = "cut"`), prereleases, GitHub App, and repairable releases
- `skills/trusted-publishing.md`: OIDC trusted publishing setup for npm, crates.io, pub.dev, and PyPI
- `examples/readme.md`: agent-grade scenario walkthroughs (quickstart, mixed workspace, release PR, publishing, MCP & CI)

<!-- {/assistantSkillBundleContents} -->

<!-- {@mcpToolsList} -->

- `monochange_validate`: validate `monochange.toml` and `.changeset` targets
- `monochange_discover`: discover packages, dependencies, and groups across the repository
- `monochange_diagnostics`: inspect pending changesets with git and review context as structured JSON
- `monochange_change`: write a `.changeset` markdown file for one or more package or group ids
- `monochange_release_preview`: prepare a dry-run release preview from discovered `.changeset` files
- `monochange_release_manifest`: generate a dry-run release manifest JSON document for downstream automation
- `monochange_affected_packages`: evaluate changeset policy from changed paths and optional labels
- `monochange_lint_catalog`: list registered manifest lint rules and presets
- `monochange_lint_explain`: explain one manifest lint rule or preset
- `monochange_analyze_changes`: analyze git diff state and return ecosystem-specific semantic changes
- `monochange_classify_changes`: compare the pull request and latest release, then return evidence-backed package bumps
- `monochange_validate_changeset`: validate one changeset against the current semantic diff

<!-- {/mcpToolsList} -->

<!-- {@mcpConfigSnippet} -->

```json
{
	"mcpServers": {
		"monochange": {
			"command": "monochange",
			"args": ["mcp"]
		}
	}
}
```

<!-- {/mcpConfigSnippet} -->

<!-- {@assistantRepoGuidance} -->

- Read `monochange.toml` (and `.monochange/overrides.toml` if present) before proposing release or CI changes.
- Run `monochange step validate` and `monochange check` before and after release-affecting edits.
- Use `monochange discover --format json` (or `monochange_discover`) to inspect package ids, group ownership, and dependency edges.
- Use `monochange step diagnose-changesets --format json` (or `monochange_diagnostics`) for a structured view of pending changesets with git and review provenance.
- Run `monochange change classify --detection-level semantic --format json --dependency-propagation public` before writing release intent; trace each proposed bump to its finding ids and review advisory or partial results.
- Use `monochange_lint_catalog` and `monochange_lint_explain` (or `monochange lint list` / `monochange lint explain`) instead of guessing lint options.
- Author changesets with `monochange create` (or `monochange_change`), one audience stream per `.changeset/*.md` file.
- Use `monochange step prepare-release --dry-run --format json` (or `monochange preview --diff`) before mutating release state.
- Use `monochange skill` and `monochange skill read <topic>` whenever you need offline reference material directly from the binary.
- Gitignore only `.monochange/local/`. Never ignore `.monochange/` as a whole: release records, prerelease state, CI memory, and `.monochange/overrides.toml` are committed state.

<!-- {/assistantRepoGuidance} -->

<!-- {@lintingPolicyReference} -->

Use this guide when the task is to configure or explain monochange's **lint rules**.

These are the rules that run through **`monochange check`** and are configured in `monochange.toml` under the top-level **`[lints]`** section. They are separate from Rust compiler or Clippy lints used to develop monochange itself.

This page is the human-readable companion to the live lint catalog. For machine-readable output or to verify the exact catalog in the installed binary, run:

```bash
monochange lint list --format json
monochange lint explain <rule-or-preset-id>
```

## What `monochange check` does

`monochange check` runs two phases:

1. normal workspace validation, similar to `monochange step validate`
2. changeset and manifest lint rules for configured package ecosystems

Common commands:

```bash
monochange check
monochange check --fix
monochange check --format json
monochange lint list
monochange lint explain cargo/recommended
```

Use `--fix` when you want monochange to apply auto-fixes where a rule supports them. Rules that are not autofixable still report diagnostics and suggested remediation.

Autofixes never destroy surrounding content: rules that rewrite a whole manifest do so by serializing a mutated copy of the parsed document, and every whole-file rewrite is validated against the target ecosystem's manifest parser before it is written. If a rewrite would produce an unparseable manifest, the fix is skipped and the original file is kept.

## Where lint rules live

Configure presets, global rules, and scoped overrides in the top-level `[lints]` section of `monochange.toml`:

```toml
[lints]
use = [
	"changesets/recommended",
	"cargo/recommended",
	"npm/recommended",
	"dart/recommended",
]
exclude = ["fixtures/**"]

[lints.rules]
"cargo/internal-dependency-workspace" = "error"
"npm/workspace-protocol" = "error"
"dart/sdk-constraint-modern" = { level = "warning", minimum = "3.6.0", require_upper_bound = false }
"dart/no-unexpected-dependency-overrides" = { level = "warning", allow_for_private = true, allow_packages = ["app_shell"] }

[[lints.scopes]]
name = "published cargo packages"
match = { ecosystems = ["cargo"], managed = true, publishable = true }
rules = { "cargo/required-package-fields" = "error" }
```

Rule configuration supports two forms:

- simple severity: `"rule-id" = "error"`, `"warning"`, or `"off"`
- detailed config: `{ level = "error", ...rule_specific_options }`

Preset rules provide the baseline. Explicit entries in `[lints.rules]` override that baseline. Scoped rules let a subset of packages be stricter or looser than the workspace default.

## Presets

| Preset                   | What it is for                                                    | Rules enabled                                                                                                                                                                                                                                                                                                                           |
| ------------------------ | ----------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `changesets/recommended` | Baseline changeset hygiene.                                       | `changesets/summary = error` with an H1 heading, `changesets/summary-description = error`, `changesets/prefer-inline = error`                                                                                                                                                                                                           |
| `cargo/baseline`         | Gentle Cargo manifest linting for onboarding existing workspaces. | `cargo/internal-dependency-workspace = warning`, `cargo/publishable-dependencies = warning`, `cargo/required-package-fields = warning`, `cargo/unlisted-package-private = warning` (`cargo/dependency-field-order`, `cargo/sorted-dependencies`, `cargo/manifest-repository` off)                                                       |
| `cargo/recommended`      | Balanced Cargo manifest policy for most workspaces.               | `cargo/internal-dependency-workspace = error`, `cargo/publishable-dependencies = error`, `cargo/required-package-fields = error`, `cargo/dependency-field-order = warning`, `cargo/sorted-dependencies = warning`, `cargo/unlisted-package-private = warning`                                                                           |
| `cargo/strict`           | Cargo policy with style rules promoted to errors.                 | Same as `cargo/recommended`, with `cargo/dependency-field-order` and `cargo/sorted-dependencies` promoted to `error`.                                                                                                                                                                                                                   |
| `npm/baseline`           | Gentle npm-family manifest linting for onboarding workspaces.     | `npm/no-duplicate-dependencies = warning`, `npm/required-package-fields = warning`, `npm/root-no-prod-deps = warning`, `npm/unlisted-package-private = warning` (`npm/workspace-protocol`, `npm/sorted-dependencies`, `npm/manifest-repository` off)                                                                                    |
| `npm/recommended`        | Balanced npm-family manifest policy.                              | `npm/no-duplicate-dependencies = error`, `npm/required-package-fields = error`, `npm/root-no-prod-deps = error`, `npm/sorted-dependencies = warning`, `npm/unlisted-package-private = warning` (`npm/workspace-protocol` and `npm/manifest-repository` off)                                                                             |
| `npm/strict`             | npm-family policy with workspace protocol and sorting enforced.   | Same as `npm/recommended`, with `npm/workspace-protocol = error` and `npm/sorted-dependencies = error`.                                                                                                                                                                                                                                 |
| `dart/baseline`          | Gentle Dart manifest linting for onboarding existing workspaces.  | `dart/sdk-constraint-present = warning`, `dart/required-package-fields = warning`, `dart/no-git-dependencies-in-published-packages = warning`, `dart/unlisted-package-private = warning` (`dart/dependency-sorted`, `dart/manifest-repository` off)                                                                                     |
| `dart/recommended`       | Balanced Dart metadata, publishability, and SDK hygiene.          | `dart/sdk-constraint-present = error`, `dart/required-package-fields = error`, `dart/no-git-dependencies-in-published-packages = error`, `dart/unlisted-package-private = error`, `dart/dependency-sorted = warning`                                                                                                                    |
| `dart/strict`            | Dart policy with workspace and Flutter policy rules enforced.     | Everything in `dart/recommended`, plus `dart/sdk-constraint-modern`, `dart/no-unexpected-dependency-overrides`, `dart/internal-path-dependency-policy`, `dart/workspace-internal-version-consistency`, `dart/flutter-package-metadata-consistent`, and `dart/assets-sorted` as errors; `dart/dependency-sorted` is promoted to `error`. |

## Available rules at a glance

| Rule id                                          | Ecosystem      | Category      | Autofix | Summary                                                                                                                             |
| ------------------------------------------------ | -------------- | ------------- | ------- | ----------------------------------------------------------------------------------------------------------------------------------- |
| `changesets/summary`                             | changesets     | correctness   | no      | Requires a changeset body to start with a summary heading.                                                                          |
| `changesets/summary-description`                 | changesets     | style         | no      | Requires the first description sentence to add information instead of repeating the summary.                                        |
| `changesets/no_section_headings`                 | changesets     | correctness   | no      | Rejects change-type headings inside changeset bodies.                                                                               |
| `changesets/prefer-inline`                       | changesets     | style         | yes     | Rewrites object change entries that repeat what the inline form already implies.                                                    |
| `changesets/bump/none`                           | changesets     | correctness   | no      | Applies scoped body policy to `none` bump entries.                                                                                  |
| `changesets/bump/patch`                          | changesets     | correctness   | no      | Applies scoped body policy to `patch` bump entries.                                                                                 |
| `changesets/bump/minor`                          | changesets     | correctness   | no      | Applies scoped body policy to `minor` bump entries.                                                                                 |
| `changesets/bump/major`                          | changesets     | correctness   | no      | Applies scoped body policy to `major` bump entries.                                                                                 |
| `changesets/types/<type>`                        | changesets     | correctness   | no      | Applies scoped body policy to a configured changelog type.                                                                          |
| `changesets/duplicate`                           | changesets     | correctness   | no      | Recognized compatibility switch for duplicate target validation; workspace validation rejects duplicate package entries regardless. |
| `cargo/dependency-field-order`                   | Cargo          | style         | yes     | Orders keys inside inline dependency tables.                                                                                        |
| `cargo/internal-dependency-workspace`            | Cargo          | correctness   | yes     | Requires internal crate dependencies to use `workspace = true`.                                                                     |
| `cargo/publishable-dependencies`                 | Cargo          | correctness   | no      | Prevents publishable crates from depending on unpublished workspace crates.                                                         |
| `cargo/required-package-fields`                  | Cargo          | correctness   | no      | Requires selected `[package]` metadata fields.                                                                                      |
| `cargo/sorted-dependencies`                      | Cargo          | style         | yes     | Sorts dependency tables alphabetically.                                                                                             |
| `cargo/unlisted-package-private`                 | Cargo          | correctness   | yes     | Requires unmanaged crates to set `publish = false`.                                                                                 |
| `cargo/manifest-repository`                      | Cargo          | correctness   | yes     | Requires `package.repository` to point at the root repository or the package subdirectory URL.                                      |
| `npm/workspace-protocol`                         | npm-family     | correctness   | yes     | Requires internal dependencies to use `workspace:` ranges.                                                                          |
| `npm/sorted-dependencies`                        | npm-family     | style         | yes     | Sorts dependency sections alphabetically.                                                                                           |
| `npm/required-package-fields`                    | npm-family     | correctness   | no      | Requires selected `package.json` metadata fields.                                                                                   |
| `npm/root-no-prod-deps`                          | npm-family     | best practice | yes     | Keeps production dependencies out of the workspace root package.                                                                    |
| `npm/no-duplicate-dependencies`                  | npm-family     | correctness   | yes     | Prevents the same dependency from appearing in multiple dependency sections.                                                        |
| `npm/unlisted-package-private`                   | npm-family     | correctness   | yes     | Requires unmanaged packages to set `private: true`.                                                                                 |
| `npm/manifest-repository`                        | npm-family     | correctness   | yes     | Requires `repository` in `package.json` to point at the root repository or the package subdirectory URL.                            |
| `dart/sdk-constraint-present`                    | Dart           | correctness   | no      | Requires `environment.sdk` in `pubspec.yaml`.                                                                                       |
| `dart/sdk-constraint-modern`                     | Dart           | best practice | no      | Enforces a modern SDK lower bound and, by default, an upper bound.                                                                  |
| `dart/dependency-sorted`                         | Dart           | style         | yes     | Sorts dependency sections in `pubspec.yaml`.                                                                                        |
| `dart/required-package-fields`                   | Dart           | correctness   | no      | Requires selected `pubspec.yaml` metadata fields.                                                                                   |
| `dart/no-git-dependencies-in-published-packages` | Dart           | correctness   | no      | Blocks `git:` dependencies in publishable packages unless allowed.                                                                  |
| `dart/unlisted-package-private`                  | Dart           | correctness   | yes     | Requires unmanaged packages to set `publish_to: none`.                                                                              |
| `dart/no-unexpected-dependency-overrides`        | Dart           | best practice | no      | Allows `dependency_overrides` only in approved packages.                                                                            |
| `dart/internal-path-dependency-policy`           | Dart           | best practice | no      | Enforces one policy for internal Dart dependency references.                                                                        |
| `dart/workspace-internal-version-consistency`    | Dart           | correctness   | no      | Requires internal hosted dependency ranges to match workspace package versions.                                                     |
| `dart/flutter-package-metadata-consistent`       | Dart / Flutter | correctness   | no      | Requires Flutter packages to declare the Flutter SDK dependency consistently.                                                       |
| `dart/assets-sorted`                             | Dart / Flutter | style         | yes     | Sorts Flutter assets and fonts.                                                                                                     |
| `dart/manifest-repository`                       | Dart           | correctness   | yes     | Requires `repository` in `pubspec.yaml` to point at the root repository or the package subdirectory URL.                            |

## Changeset lint rules

Changeset lint rules use the same `[lints.rules]` table as manifest rules. They are evaluated while markdown changesets are loaded by validation and release workflows.

```toml
[lints]
use = ["changesets/recommended"]

[lints.rules]
"changesets/no_section_headings" = "error"
"changesets/summary" = { level = "error", required = true, heading_level = 1, min_length = 12, max_length = 80, forbid_trailing_period = true, forbid_conventional_commit_prefix = true, require_description = true }
"changesets/summary-description" = "error"
"changesets/bump/major" = { level = "error", required_sections = ["Impact", "Migration"], min_body_chars = 120, require_code_block = true }
"changesets/types/breaking" = { level = "error", forbidden_headings = ["Breaking", "Breaking changes"], required_sections = ["Impact", "Migration"], required_bump = "major" }
```

### `changesets/summary`

**Why:** every changeset should be understandable from a compact, release-note-ready heading.

**What it checks:** the first heading in a changeset body. It can require a heading, constrain its level and length, ban trailing periods, ban conventional-commit prefixes, and require descriptive body text after the heading.

The `changesets/recommended` preset requires an H1 summary. The release-note renderer chooses the final heading depth, so authors do not need to anticipate whether an entry will be rendered compactly or expanded.

**Useful options:**

- `required`: require the summary heading.
- `heading_level`: require a Markdown heading level from `1` to `6`.
- `min_length` / `max_length`: constrain summary text length.
- `forbid_trailing_period`: reject summaries ending in `.`.
- `forbid_conventional_commit_prefix`: reject summaries such as `feat: add parser`.
- `require_description`: require a non-empty paragraph after the heading.

### `changesets/summary-description`

**Why:** repeating the headline as the first sentence makes a changeset look longer without telling the reader anything new.

**What it checks:** after normalizing case, punctuation, and whitespace, the first description sentence must differ from the summary. Use the description to explain impact, behavior, or required action.

**Without the rule:**

```markdown
# Show publish results clearly

Show publish results clearly.
```

**With the rule:**

```markdown
# Show publish results clearly

Publish now ends with package counts and one outcome row per package, so CI logs expose the result without requiring debug output.
```

### `changesets/no_section_headings`

**Why:** change types already come from the changeset entries. Repeating them as body headings creates noisy generated changelogs.

**With the rule:** headings that duplicate configured changelog types, such as `## Breaking` or `## Fix`, are rejected.

### `changesets/prefer-inline`

**Why:** change entries read best in the inline `target: type` form. Writing an object that only repeats what the inline form already implies adds noise for agents and humans authoring changesets.

**What it checks:** object (table) change entries whose fields are exactly equivalent to the inline form:

- `type` alone (`core: { type: "feat" }`),
- `type` plus a `bump` that the type already implies (`core: { type: "feat", bump: "minor" }`, since `feat` implies `minor`), and
- a bare `bump` whose keyword is also a configured change type that implies the same bump (`core: { bump: "minor" }`, since `minor` is a change type with default bump `minor`; the inline entry keeps the bump and gains the type).

Entries with a `version`, a `caused_by`, an unknown field, an unknown change type, or a `bump` that disagrees with the type default are left untouched, because the inline form cannot express them without changing meaning. A bare `bump: none` is also left alone: changeset validation rejects it outright.

**Before:**

```markdown
---
"@monochange/cli":
  bump: minor
  type: feat
---
```

**After (`monochange check --fix`):**

```markdown
---
"@monochange/cli": feat
---
```

The rule is on by default for every project and included in `changesets/recommended`.

### `changesets/bump/<severity>`

**Why:** different bump severities can require different explanation standards. A `major` bump often needs impact and migration notes, while a `patch` bump may only need a concise description.

**Supported severities:** `none`, `patch`, `minor`, and `major`.

**Useful options:**

- `required_sections`: headings that must appear in the body.
- `forbidden_headings`: headings that must not appear in the body.
- `min_body_chars` / `max_body_chars`: body length bounds.
- `require_code_block`: require a fenced code block.
- `required_bump`: require entries governed by this rule to use a specific bump severity.

### `changesets/types/<type>`

**Why:** changelog types can carry their own policy. For example, a `breaking` type can require migration notes even if a repository has multiple bump severities.

The `<type>` segment must match a configured changelog type. It accepts the same scoped options as `changesets/bump/<severity>`.

### `changesets/duplicate`

**Why:** a changeset should not target the same effective package more than once.

Duplicate package entries are rejected by workspace validation. The rule id remains recognized in `[lints.rules]` for compatibility with existing configurations that explicitly turn it on or off.

## Cargo manifest lint rules

Cargo rules apply to discovered `Cargo.toml` package manifests and, where needed, the workspace package graph.

### `cargo/dependency-field-order`

**Why:** keeps inline dependency tables visually consistent.

**What it checks:** preferred key order inside dependency tables:

1. `workspace` or `version`
2. `default-features` / `default_features`
3. `features`
4. other keys like `optional`, `path`, `registry`, `package`, `git`, `branch`, `tag`, `rev`

**Without the rule:**

```toml
serde = { features = ["derive"], workspace = true }
```

**With the rule:**

```toml
serde = { workspace = true, features = ["derive"] }
```

**Options:**

- `fix`: defaults to `true`; rewrites the dependency entry when safe.

### `cargo/internal-dependency-workspace`

**Why:** internal workspace dependencies should usually be declared through the workspace rather than carrying their own explicit version strings.

**Without the rule:**

```toml
[dependencies]
monochange_core = { path = "../monochange_core", version = "0.1.0" }
```

**With the rule:**

```toml
[dependencies]
monochange_core = { workspace = true }
```

**When to use it:** when the repository wants one workspace-owned version source for internal crates.

**Options:**

- `require_workspace`: defaults to `true`; require internal dependencies to use `workspace = true`.
- `fix`: defaults to `true`; rewrites safe internal dependency entries.

### `cargo/publishable-dependencies`

**Why:** a crate that can be published should not depend on an internal workspace crate that cannot be published. That leaves registry consumers unable to resolve the dependency.

**What it checks:** publishable Cargo packages and their internal Cargo dependencies. If the dependent package is publishable, any internal dependency it relies on must also be publishable.

**Without the rule:**

```toml
# crates/app/Cargo.toml
[package]
name = "app"
version = "0.1.0"

[dependencies]
internal_helper = { workspace = true }

# crates/internal_helper/Cargo.toml
[package]
name = "internal_helper"
version = "0.1.0"
publish = false
```

**With the rule:** either make `internal_helper` publishable, remove the dependency from the publishable crate, or mark the depending crate private too.

**Autofix:** no. This is a release policy decision, so monochange reports the dependency chain instead of changing publishability for you.

### `cargo/required-package-fields`

**Why:** published crates should consistently carry the metadata your repository expects.

**Default required fields:**

- `description`
- `license`
- `repository`

**Without the rule:**

```toml
[package]
name = "example"
version = "0.1.0"
```

**With the rule:** monochange reports the missing fields so package metadata stays consistent.

**Options:**

- `fields`: replace the default required-field list.

Example:

```toml
[lints.rules]
"cargo/required-package-fields" = { level = "error", fields = ["description", "license"] }
```

### `cargo/sorted-dependencies`

**Why:** alphabetized dependency tables are easier to review and reduce noisy diffs.

**Without the rule:**

```toml
[dependencies]
zzzz = "1.0"
aaaa = "1.0"
mmmm = "1.0"
```

**With the rule:**

```toml
[dependencies]
aaaa = "1.0"
mmmm = "1.0"
zzzz = "1.0"
```

**Options:**

- `fix`: defaults to `true`; rewrites dependency sections in sorted order.

### `cargo/unlisted-package-private`

**Why:** a Cargo package that is not listed in `monochange.toml` should not be accidentally publishable.

**With the rule:** monochange requires either:

- adding the package to `monochange.toml`, or
- marking it private with `publish = false`.

**Without the rule:**

```toml
[package]
name = "experimental-crate"
version = "0.1.0"
```

**With the rule:**

```toml
[package]
name = "experimental-crate"
version = "0.1.0"
publish = false
```

**Options:**

- `fix`: defaults to `true`; inserts `publish = false` when safe.

### `cargo/manifest-repository`

**Why:** package registry pages should send readers to the exact source directory for the package they are using. In monorepos, a root repository URL is correct for root-level packages, but packages under subdirectories should link to that subdirectory on the configured default branch.

**What it checks:** the rule compares `[package].repository` with the repository URL derived from `[source]` in `monochange.toml`:

- root-level packages must use the base repository URL, such as `https://github.com/acme/widgets`
- subdirectory packages must use `{repo_url}/tree/{default_branch}/{relative_package_dir}`, such as `https://github.com/acme/widgets/tree/main/crates/widget_core`
- if `[source]` is missing, the rule skips because monochange cannot derive the canonical repository URL

Cargo manifests may also use `repository = { workspace = true }`. By default, this rule resolves that inheritance from the root `Cargo.toml`'s `[workspace.package].repository`, falling back to root `[package].repository`. If the inherited root value does not point at the package subdirectory, the rule reports the package manifest and can replace the inherited inline table with an explicit repository URL.

**Without the rule:**

```toml
[package]
name = "widget_core"
version = "0.1.0"
repository = "https://github.com/acme/widgets"
```

**With the rule:**

```toml
[package]
name = "widget_core"
version = "0.1.0"
repository = "https://github.com/acme/widgets/tree/main/crates/widget_core"
```

**Configuration:**

```toml
[lints.rules]
"cargo/manifest-repository" = "error"
```

Set `allow_workspace_inheritance = true` only when you intentionally want to permit `repository = { workspace = true }` without resolving it against the package path:

```toml
[lints.rules]
"cargo/manifest-repository" = { level = "error", allow_workspace_inheritance = true }
```

**Autofix:** run `monochange check --fix` to insert a missing `repository`, replace an incorrect value, or convert `repository = { workspace = true }` into the explicit URL required for the package directory. There is no per-rule `fix` option; applying fixes is controlled by the CLI flag.

## npm-family manifest lint rules

npm-family rules apply to `package.json` manifests discovered through npm, pnpm, yarn, and Bun.

### `npm/workspace-protocol`

**Why:** internal workspace dependencies should use the `workspace:` protocol so local workspace intent is explicit.

**Without the rule:**

```json
{
	"dependencies": {
		"@acme/shared": "^1.2.0"
	}
}
```

**With the rule:**

```json
{
	"dependencies": {
		"@acme/shared": "workspace:*"
	}
}
```

**When to use it:** npm, pnpm, yarn, and Bun workspaces where internal packages should not drift to plain registry ranges.

**Options:**

- `require_for_private`: defaults to `false`; also enforce the rule for private packages.
- `fix`: defaults to `true`; rewrites internal dependency ranges to `workspace:` ranges.

### `npm/sorted-dependencies`

**Why:** alphabetized dependency sections reduce review noise and make package diffs easier to scan.

**Without the rule:**

```json
{
	"dependencies": {
		"zod": "^4.0.0",
		"chalk": "^5.0.0"
	}
}
```

**With the rule:**

```json
{
	"dependencies": {
		"chalk": "^5.0.0",
		"zod": "^4.0.0"
	}
}
```

**Options:**

- `fix`: defaults to `true`; rewrites dependency sections in sorted order.

### `npm/required-package-fields`

**Why:** package metadata should stay consistent across publishable npm packages.

**Default required fields:**

- `description`
- `repository`
- `license`

**Without the rule:**

```json
{
	"name": "@acme/app",
	"version": "1.0.0"
}
```

**With the rule:** monochange reports the missing metadata fields.

**Options:**

- `fields`: replace the default required-field list.

### `npm/root-no-prod-deps`

**Why:** the workspace root `package.json` is usually orchestration-only and should keep runtime dependencies out of the root package.

**Without the rule:**

```json
{
	"dependencies": {
		"react": "^19.0.0"
	}
}
```

**With the rule:** move those to `devDependencies` when the root package is only a workspace manager.

**Options:**

- `fix`: defaults to `true`; moves root `dependencies` into `devDependencies`.

### `npm/no-duplicate-dependencies`

**Why:** the same dependency should not appear in multiple dependency sections unless the repository has a very deliberate reason.

**Without the rule:**

```json
{
	"dependencies": {
		"typescript": "^5.0.0"
	},
	"devDependencies": {
		"typescript": "^5.0.0"
	}
}
```

**With the rule:** monochange reports the duplicate and can remove redundant entries from later sections when safe.

**Options:**

- `fix`: defaults to `true`; removes duplicate entries from later sections.

### `npm/unlisted-package-private`

**Why:** a package not declared in `monochange.toml` should not remain publishable by accident.

**With the rule:** monochange requires either:

- adding the package to `monochange.toml`, or
- marking it private in `package.json`.

**Without the rule:**

```json
{
	"name": "@acme/experimental",
	"version": "0.1.0"
}
```

**With the rule:**

```json
{
	"name": "@acme/experimental",
	"private": true,
	"version": "0.1.0"
}
```

**Options:**

- `fix`: defaults to `true`; inserts `private: true` when safe.

### `npm/manifest-repository`

**Why:** npm package metadata should link users to the exact source folder for that package. In monorepos, a root repository URL is correct only for root-level packages; packages in subdirectories should link directly to their package directory on the configured default branch.

**What it checks:** the rule compares `repository` in `package.json` with the repository URL derived from `[source]` in `monochange.toml`:

- root-level packages must use the base repository URL, such as `https://github.com/acme/widgets`
- subdirectory packages must use `{repo_url}/tree/{default_branch}/{relative_package_dir}`, such as `https://github.com/acme/widgets/tree/main/packages/widget-core`
- if `[source]` is missing, the rule skips because monochange cannot derive the canonical repository URL

**Without the rule:**

```json
{
	"name": "@acme/widget-core",
	"version": "0.1.0",
	"repository": "https://github.com/acme/widgets"
}
```

**With the rule:**

```json
{
	"name": "@acme/widget-core",
	"version": "0.1.0",
	"repository": "https://github.com/acme/widgets/tree/main/packages/widget-core"
}
```

**Configuration:**

```toml
[lints.rules]
"npm/manifest-repository" = "error"
```

**Autofix:** run `monochange check --fix` to insert a missing `repository` or replace an incorrect value. There is no per-rule `fix` option; applying fixes is controlled by the CLI flag.

## Dart manifest lint rules

Dart rules apply to `pubspec.yaml` manifests, including Flutter packages when a pubspec has Flutter-specific metadata.

### `dart/sdk-constraint-present`

**Why:** every managed Dart package should declare the SDK range it expects rather than inheriting whatever the developer machine happens to provide.

**With the rule:** monochange reports any `pubspec.yaml` that omits `environment.sdk`.

**Without the rule:**

```yaml
name: app
version: 1.0.0
```

**With the rule:**

```yaml
name: app
version: 1.0.0
environment:
  sdk: ">=3.6.0 <4.0.0"
```

### `dart/sdk-constraint-modern`

**Why:** old or overly broad SDK ranges quietly expand your support policy and make releases harder to reason about.

**Default policy:**

- minimum lower bound: `3.0.0`
- upper bound required by default

**Options:**

- `minimum`: override the minimum lower bound for your workspace.
- `require_upper_bound`: set to `false` if your policy intentionally omits an upper bound.

Example:

```toml
[lints.rules]
"dart/sdk-constraint-modern" = { level = "warning", minimum = "3.6.0", require_upper_bound = false }
```

### `dart/dependency-sorted`

**Why:** alphabetized `dependencies`, `dev_dependencies`, and `dependency_overrides` blocks reduce review noise and make Dart manifest diffs easier to scan.

**Without the rule:**

```yaml
dependencies:
  zeta: ^1.0.0
  alpha: ^1.0.0
```

**With the rule:**

```yaml
dependencies:
  alpha: ^1.0.0
  zeta: ^1.0.0
```

**Options:**

- `fix`: defaults to `true`; rewrites dependency sections in sorted order.

### `dart/required-package-fields`

**Why:** managed publishable Dart packages should carry the metadata your repository expects before release.

**Default required fields:**

- `description`
- `repository`

**Without the rule:**

```yaml
name: app
version: 1.0.0
```

**With the rule:** monochange reports missing metadata fields for publishable packages.

**Options:**

- `fields`: replace the default required-field list.

Example:

```toml
[lints.rules]
"dart/required-package-fields" = { level = "error", fields = ["description", "repository", "homepage"] }
```

### `dart/no-git-dependencies-in-published-packages`

**Why:** published Dart packages should resolve from hosted dependencies, not source-control dependencies, unless the repository explicitly allows an exception.

**Without the rule:**

```yaml
dependencies:
  shared:
    git:
      url: https://github.com/acme/shared.git
```

**With the rule:** monochange reports `git:` dependencies in publishable packages unless the dependency name appears in the allow list.

**Options:**

- `allow`: list dependency names that may use `git:` sources.

Example:

```toml
[lints.rules]
"dart/no-git-dependencies-in-published-packages" = { level = "error", allow = ["shared"] }
```

### `dart/unlisted-package-private`

**Why:** a Dart package that is not listed in `monochange.toml` should not be accidentally publishable.

**With the rule:** monochange requires either:

- adding the package to `monochange.toml`, or
- marking it private with `publish_to: none`.

**Without the rule:**

```yaml
name: experimental
version: 0.1.0
```

**With the rule:**

```yaml
name: experimental
version: 0.1.0
publish_to: none
```

**Options:**

- `fix`: defaults to `true`; inserts `publish_to: none` when safe.

### `dart/no-unexpected-dependency-overrides`

**Why:** `dependency_overrides` are sometimes necessary, but they should usually be limited to private packages or a small allow list of explicitly approved packages.

**With the rule:** monochange reports `dependency_overrides` unless they are allowed by privacy or package name.

**Options:**

- `allow_for_private`: defaults to `true`; allow overrides in private packages.
- `allow_packages`: list package names that may keep `dependency_overrides`.

Example:

```toml
[lints.rules]
"dart/no-unexpected-dependency-overrides" = { level = "warning", allow_for_private = true, allow_packages = ["app_shell"] }
```

### `dart/internal-path-dependency-policy`

**Why:** monorepos usually want one consistent policy for how internal Dart packages reference each other.

**Default policy:** strict mode expects internal packages to use `path:` references unless the pubspec declares `resolution: workspace`.

With Dart workspace resolution, Dart resolves versioned internal dependencies to local workspace packages automatically. In that mode, monochange requires version constraints and reports `path:` references with the message "use version constraints (not `path:`) when resolution is workspace".

**Options:**

- `mode`: choose `"path"` or `"hosted"` for packages that do not use `resolution: workspace`.

Example:

```toml
[lints.rules]
"dart/internal-path-dependency-policy" = { level = "error", mode = "hosted" }
```

### `dart/workspace-internal-version-consistency`

**Why:** when workspace packages reference each other with hosted version ranges, those ranges should not drift away from the current workspace version.

**With the rule:** monochange compares internal dependency version references against the discovered workspace package version and reports mismatches. Use `monochange versions sync --dry-run` to preview automatic repairs for supported manifests, then rerun without `--dry-run` to update supported internal dependency references.

### `dart/flutter-package-metadata-consistent`

**Why:** packages with a `flutter` section should declare the Flutter SDK dependency consistently so they are unmistakably Flutter packages.

**With the rule:** monochange requires `dependencies.flutter = { sdk = flutter }` in `pubspec.yaml` terms, expressed as the YAML mapping form.

**Without the rule:**

```yaml
name: widgets
flutter:
  assets:
    - assets/logo.png
```

**With the rule:**

```yaml
name: widgets
dependencies:
  flutter:
    sdk: flutter
flutter:
  assets:
    - assets/logo.png
```

### `dart/assets-sorted`

**Why:** stable ordering for `flutter.assets` and `flutter.fonts` reduces noisy diffs in Flutter packages.

**Without the rule:**

```yaml
flutter:
  assets:
    - assets/zeta.png
    - assets/alpha.png
```

**With the rule:**

```yaml
flutter:
  assets:
    - assets/alpha.png
    - assets/zeta.png
```

**Options:**

- `fix`: defaults to `true`; rewrites Flutter assets and fonts in sorted order.

### `dart/manifest-repository`

**Why:** Dart and Flutter package metadata should link users to the exact source folder for that package. In monorepos, a root repository URL is correct only for root-level packages; packages in subdirectories should link directly to their package directory on the configured default branch.

**What it checks:** the rule compares `repository` in `pubspec.yaml` with the repository URL derived from `[source]` in `monochange.toml`:

- root-level packages must use the base repository URL, such as `https://github.com/acme/widgets`
- subdirectory packages must use `{repo_url}/tree/{default_branch}/{relative_package_dir}`, such as `https://github.com/acme/widgets/tree/main/packages/widget_core`
- if `[source]` is missing, the rule skips because monochange cannot derive the canonical repository URL

**Without the rule:**

```yaml
name: widget_core
version: 0.1.0
repository: https://github.com/acme/widgets
```

**With the rule:**

```yaml
name: widget_core
version: 0.1.0
repository: https://github.com/acme/widgets/tree/main/packages/widget_core
```

**Configuration:**

```toml
[lints.rules]
"dart/manifest-repository" = "error"
```

**Autofix:** run `monochange check --fix` to insert a missing `repository` or replace an incorrect value. There is no per-rule `fix` option; applying fixes is controlled by the CLI flag.

## What `monochange check` looks like in practice

Use plain text for local review:

```bash
monochange check
```

Apply safe auto-fixes where possible:

```bash
monochange check --fix
```

Use JSON for CI or MCP-style tooling:

```bash
monochange check --format json
```

`monochange check` fails when lint errors are present, so it is appropriate for CI gates.

## Recommended workflow

For repository work:

```bash
monochange step validate
monochange check
monochange preview --diff
```

<!-- {/lintingPolicyReference} -->

<!-- {@manifestRepositoryLintReadmeSummary} -->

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

<!-- {@publishDryRunChecks} -->

Publishing is the only release phase that cannot be rolled back. A broken release commit is fixed with a follow-up commit, and release tags can be deleted and re-created, but registry publications are permanent: when a multi-package publish fails partway, earlier packages are already live, later packages are missing, and cleanup usually means manual unpublishing or burned version numbers.

Run a dry-run publish check before anything mutates:

```bash
monochange publish packages --dry-run
```

The dry run resolves the same publish set and dependency-aware batches as a real publish, checks each selected version against its registry, and validates the configured publishing flow without mutating any registry. Repositories commonly expose it through a configured workflow command such as `monochange run publish-check` or through a lint script.

Use it at two checkpoints:

1. **A required CI job on every pull request.** Changes that would break publication fail CI instead of merging. This protects the default branch, but the pull request tree is not yet the release tree, so problems that only appear after versions change can still slip through.
2. **A simulated release commit.** In the same pull request, create a local release commit without pushing (`monochange prepare && monochange step commit-release`, or your repository's release workflow), run `monochange publish packages --dry-run` against that tree, then discard the commit. This validates the exact bumped versions, manifests, and changelogs the release will publish, and it is the strongest pre-merge signal.

For compiled ecosystems, also verify packages build from their packaged tarballs (for example `cargo package --workspace`) so a tarball that cannot compile fails CI instead of surfacing during publication.

Keep a dry-run publish check in the release workflow as the final gate before real publication. A problem that slips past CI then fails the release job before tags and hosted releases are created, so the fix is another commit instead of rolling back half-published registries.

<!-- {/publishDryRunChecks} -->

<!-- {@publishWholeReleaseGate} -->

Run this gate in CI after the release commit and before any publish step. It does not publish anything.

```bash
set -euo pipefail

mkdir -p .monochange/local
readiness=.monochange/local/readiness.json
plan=.monochange/local/publish-plan.json

monochange publish readiness --from HEAD --cross-cohort-dependencies block --format json --output "$readiness"
jq -e '.status == "ready"' "$readiness" >/dev/null
monochange step plan-publish-rate-limits --mode publish --readiness "$readiness" --format json > "$plan"
```

Omit `--package` from both commands to cover every package in the recorded release. The saved report tells the planner which packages are approved, so do not keep a second package list.

Always check the top-level `status`, because `monochange publish readiness` can succeed when the status is `blocked`. Upstream versions missing from their registry, failed registry lookups, and packages with `mode = "external"` all block the release. A check for one kind of finding lets the others through.

This gate is stricter than the planner on purpose. The planner checks readiness again and keeps only packages that are ready in both the saved and the fresh report, so on its own it can plan the ready part of a blocked release. Without `--cross-cohort-dependencies block`, unconfirmed versions from other cohorts are only warnings.

<!-- {/publishWholeReleaseGate} -->

<!-- {@graduateReleaseConfig} -->
{% raw %}
```toml
[source]
provider = "github"
owner = "acme"
repo = "shop"

[source.releases]
enabled = true
branches = ["release/*"] # tag only what was merged into a release branch

[source.pull_requests]
enabled = true
strategy = "cut"
base = "main"
branch_prefix = "monochange/release"
title = "chore(release): release {{ cut_id }}"
labels = ["release"]

[source.pull_requests.cut]
trigger = "manual" # nothing cuts a release when `main` moves
source_commit = "head"
branch_template = "release/{{ cut_id }}"

[source.pull_requests.sync]
mode = "semantic_pr"
branch = "monochange/sync-release"
auto_merge = false # `true` needs "Allow auto-merge" in the repository settings

[cli.graduate]
help_text = "Release a commit that staging ran"
inputs = [
	{ name = "from", type = "string" },
	{ name = "refresh", type = "boolean", default = false },
]
steps = [
	{ type = "PrepareRelease", inputs = ["from", "refresh"] },
	{ type = "CommitRelease", inputs = ["from", "refresh"] },
	{ type = "OpenReleaseRequest", inputs = ["from", "refresh"] },
]
```
{% endraw %}
<!-- {/graduateReleaseConfig} -->

<!-- {@graduateReleaseRules} -->

- **Pass a full commit SHA to `--from`.** Every step resolves the value again, and preparing the release moves `HEAD`, so `HEAD~1` fails in the second step.
- **A release takes everything up to its commit.** Keep a finished change out of production with a feature flag, or graduate the commit before it.
- **The release commit is never on `main`.** A check like "the tag must be on `main`" always fails. Read the commit it was cut from instead: `monochange step release-record --from <tag> --format json --jq .record.cut_base_commit`.
- **A tag pushed with `GITHUB_TOKEN` starts no workflow**, and neither does anything else that token does, except [`workflow_dispatch` and `repository_dispatch`](https://docs.github.com/en/actions/concepts/security/github_token). Start the deployment with `gh workflow run`, which needs `actions: write`.
- **Publishing a draft release starts `on: release`, not `on: push: tags`.** monochange has pushed the tag before.
- **GitHub runs the workflow file of the branch that was pushed.** After the merge, that is the copy in the released commit. A commit from before you added these workflows cannot be graduated.
- **Merge the sync pull request soon.** Until then, `main` shows the old version. The next release still gets the right one from the tags.
- **Exclude `.monochange/` and the changelog from your formatter's check.** monochange writes both its own way. Otherwise the release pull request fails that check, and so does `main` after the sync, which stops a staging deployment that waits for passed checks.

<!-- {/graduateReleaseRules} -->
