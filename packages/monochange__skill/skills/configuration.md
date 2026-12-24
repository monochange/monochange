# monochange.toml configuration

`monochange.toml` is where you declare package ids, group release identities, changelog rendering, versioned files, source providers, lint rules, and custom CLI workflows.

Read the file before editing changesets or suggesting commands. Two repositories using monochange can have completely different package ids, group names, and workflow commands.

## Minimal configuration

The smallest useful config declares package ids and a default ecosystem:

```toml
[defaults]
# Ecosystem used by any [package.*] table that omits `type`.
package_type = "npm"
# Severity added to a dependent package when this package changes.
parent_bump = "patch"

[package."@acme/api"]
path = "packages/api"

[package."@acme/ui"]
path = "packages/ui"

[ecosystems.npm]
enabled = true
```

`path` is required and is relative to the workspace root. `type` is required unless `[defaults].package_type` supplies it.

Declare `type` per package when the repository mixes ecosystems:

```toml
[package."@acme/ui"]
path = "packages/ui"
type = "npm"

[package.acme_core]
path = "crates/acme_core"
type = "cargo"

[package.acme_cli]
path = "crates/acme_cli"
type = "cargo"
```

Supported types are `cargo`, `npm`, `dart`, `python`, `go`, `swift`, `cocoapods`, `gradle`, and `github_actions` (`flutter` is accepted as an alias for `dart`; `deno` is deprecated). See [ecosystems.md](./ecosystems.md) for per-ecosystem rules.

## Package fields

Every package accepts the following fields:

```toml
[package."@acme/api"]
path = "packages/api" # required, relative to the workspace root
type = "npm" # required unless [defaults].package_type is set
tag = false # skip creating a Git tag for this package
release = false # skip creating a provider release for this package
version_format = "namespaced" # tag shape; see "Version formats" below
version_source = "manifest" # "manifest" or "tag"; see "Tag-versioned packages"
bump_ceiling = "minor" # cap the severity classification may propose
classification_enforced = false # make classification advisory for this package
empty_update_message = "No direct changes; released with the group." # changelog fallback
release_title = "Acme API {{ version }}" # provider release title template
changelog_version_title = "v{{ version }}" # changelog heading template
ignore_ecosystem_versioned_files = false # skip this ecosystem's default versioned files
additional_paths = ["packages/api/**"] # extra globs that map changes to this package
ignored_paths = ["packages/api/docs/**"] # globs excluded from this package's changes
excluded_changelog_types = ["docs"] # note types that never appear in this changelog
versioned_files = ["Cargo.toml"] # extra files to version-stamp
```

`changelog`, `cli`, and `publish` take either a shorthand or a table. `changelog` accepts `true`, `false`, or a path string:

```toml
[package."@acme/api"]
path = "packages/api"
changelog = true # use {{ path }}/CHANGELOG.md
# changelog = false            # no changelog file for this package
# changelog = "docs/api.md"    # use this exact path
```

## Version formats

`version_format` decides the Git tag used for a release owner. The default, `namespaced`, produces collision-safe tags such as `@acme/api/v1.2.3`:

```toml
[package."@acme/api"]
path = "packages/api"
version_format = "namespaced" # @acme/api/v1.2.3
```

Use `primary` for the single release owner that should claim top-level tags:

```toml
[package.cli]
path = "crates/cli"
type = "cargo"
version_format = "primary" # v1.2.3
```

You can also supply a template. It must contain `{{ version }}`, and `{{ name }}`, `{{ ecosystem }}`, and `{{ repository }}` are also available:

```toml
[package.cli]
path = "crates/cli"
type = "cargo"
version_format = "{{ ecosystem }}/{{ name }}/v{{ version }}" # cargo/cli/v1.2.3
```

Only one package or group may use `primary`.

## Release titles

Each release renders two titles: the **release title** becomes the provider release name (the GitHub release heading), and the **changelog version title** becomes the `##` heading for that release in each changelog file. Both accept minijinja templates and resolve most-specific-first: the field on the package or group, then `[defaults]`, then a built-in default chosen by the owner's `version_format`:

- `primary` release title: `v{{ version }} ({{ date }})`
- `namespaced` release title: `{{ id }} v{{ version }} ({{ date }})`
- changelog titles link the bare version, for example `[{{ version }}]({{ tag_url }}) ({{ date }})` for primary owners

Available variables: `{{ id }}` (package or group id), `{{ version }}`, `{{ previous_version }}`, `{{ date }}`, `{{ time }}`, `{{ datetime }}`, `{{ changes_count }}`, `{{ tag_url }}`, and `{{ compare_url }}`.

```toml
[defaults]
release_title = "Acme API v{{ version }} ({{ date }})"

[group.sdk]
changelog_version_title = "SDK {{ version }} ({{ date }})"
```

Titles render once, when the release is prepared. The rendered release title is persisted in the release record and replayed when the provider release is published from git history, so editing the template does not change the names of already-prepared releases.

## Tag-versioned packages

By default, release planning reads the current version from the package manifest. Set `version_source = "tag"` when the version lives in the Git tag instead, which is common for GitHub Actions repositories and other packages whose manifest carries no version:

```toml
[package.web]
path = "."
type = "npm"
version_source = "tag"
initial_version = "0.1.0" # baseline when no matching tag exists yet
```

Without `initial_version`, a tag-versioned package with no matching repository tag produces a warning and no release target.

## Floating tags

`floating_tags` declares moving aliases that `tag-release` force-moves to each non-prerelease release tag:

```toml
[package.cli]
path = "crates/cli"
type = "cargo"
version_format = "primary"
# After tagging v1.2.3, also move v1.2 and v1 to that commit.
floating_tags = ["v{{ major }}.{{ minor }}", "v{{ major }}"]
```

Alias templates support `{{ major }}`, `{{ minor }}`, `{{ patch }}`, plus the `version_format` variables. Floating tags are skipped for prereleases, never receive provider releases, and are excluded from baseline and previous-tag resolution.

## Prerelease mode

Use `[prerelease]` for a repeatable alpha, beta, or rc series before a stable release:

```toml
[prerelease]
enabled = true
channel = "alpha"
numbering = "increment" # increment | date | datetime
base = "planned" # planned | current-stable | fixed
keep_changesets = true
changelog = false
release_notes = true
publish_packages = false
write_manifests = true
```

`planned` computes the stable base from changesets; `current-stable` uses the original stable version; `fixed` requires `base_version`. Optional `branches` overrides the stable release branch policy for prerelease tag/publish checks. `[source.releases].prerelease` only marks provider release objects; it does not enable this version-planning mode.

`monochange preview --format json` checks the plan before local preparation. Repeated `monochange prepare` runs advance the series using committed `.monochange/prerelease-state.json`, preserve changesets by default, and skip changelog file writes by default. Hosted release notes still render, with only changesets added since the preceding prerelease in that series. Changing `channel` restarts increment numbering and the notes delta. Keep state outside `.monochange/local/`; do not discard it to work around diagnostics. Disable prerelease mode when preparing the final stable release; successful stable preparation removes the state file. See the [configuration guide](https://monochange.github.io/monochange/guide/04-configuration.html#prerelease-mode) for the complete state and notes lifecycle.

## Bump propagation to dependents

`bump_propagation` declares what this target's own changes mean for the packages that depend on it:

```toml
[defaults]
# Workspace-wide fallback for dependents with no package or group declaration.
bump_propagation = "inherit"
bump_propagation_max = "major"

[package.core]
# Dependents match this package's severity, never exceeding minor.
bump_propagation = "inherit"
bump_propagation_max = "minor"

[package.tooling]
# Dependents always receive at least a minor bump.
bump_propagation = "minor"

[package.leaf]
# Dependents never release because of this package.
bump_propagation = "none"

[group.sdk]
packages = ["core"]
# A group declaration applies to members that declare nothing.
bump_propagation = "major"
```

`inherit` matches the target's own release severity, so breaking changes in the package mean breaking changes for its dependents. A fixed severity (`none`, `patch`, `minor`, `major`) is a floor. `bump_propagation_max` clamps inherit mode and is rejected without `bump_propagation = "inherit"`. Declarations resolve most-specific-first: package beats group beats `[defaults]`, and targets matching no declaration fall back to the `[defaults].parent_bump` floor.

## Groups

A group gives several packages one outward version, tag, and changelog:

```toml
[group.sdk]
packages = ["@acme/api", "@acme/ui"]
tag = true # create a Git tag for the group
release = true # create a provider release for the group
version_format = "primary" # the group owns top-level v1.2.3 tags
changelog = { path = "CHANGELOG.md", format = "keep_a_changelog", include = "all" }
```

Groups accept the same release-identity fields as packages plus `packages`. Group members must already be declared under `[package.<id>]`, package and group ids share one namespace, and a package may belong to only one group. Group `tag`, `release`, and `version_format` override the member packages.

`changelog.include` filters which member-targeted changesets reach the group changelog:

```toml
[group.sdk.changelog]
path = "docs/sdk-changelog.md"
# "all" (default), "group-only", or an explicit list of member ids.
include = ["@acme/cli"]
```

With a list, a member-targeted changeset appears only when every target in that changeset is listed.

This filter applies only to the group's changelog file. `monochange notes` and provider release notes render the complete release content for their selected stream/output; they do not inherit `changelog.include`.

Use a group only for packages that genuinely release as one unit. A group collapses several package releases into a single outward release identity, so unrelated packages should stay out.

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

`versioned_files` lists extra files that `PrepareRelease` should version-stamp. A bare string infers the package ecosystem:

```toml
[package.acme_core]
path = "crates/acme_core"
type = "cargo"
versioned_files = ["Cargo.toml"]
```

Use explicit entries for groups, for dependency sections, and for paths that need a glob:

```toml
[group.sdk]
packages = ["@acme/api", "@acme/ui"]
versioned_files = [
	# Stamp a nested manifest. Groups must use explicit entries because a group
	# can span ecosystems, so the ecosystem cannot be inferred.
	{ path = "package.json", type = "npm" },
	# Stamp a glob-matched file at any depth.
	{ path = "**/install.sh", regex = 'SDK_VERSION="(?<version>\d+\.\d+\.\d+)"' },
]
```

Typed entries can also rewrite dependency ranges. `prefix` controls the range operator:

```toml
versioned_files = [
	# Write internal npm dependencies as tilde ranges, for example "~1.2.3".
	{ path = "package.json", type = "npm", fields = ["dependencies"], prefix = "~" },
	# Write a bare version into one field of a TOML manifest.
	{ path = "Cargo.toml", type = "cargo", fields = ["workspace.metadata.bin.monochange.version"], prefix = "" },
]
```

Accepted prefixes are `^`, `~`, `>=`, `=`, `v`, and `""`. Without one, typed entries use the ecosystem default: `^` for npm and dart, `>=` for python, `v` for go, and empty for cargo. `[ecosystems.<name>] dependency_version_prefix` overrides this default for typed `versioned_files` entries only. Automatic native dependency synchronization during preparation uses its own default strategy; changing the ecosystem prefix alone does not change native manifests. Add a typed entry for each native manifest whose dependency prefix you want to override. Selected entries run after native synchronization and before lockfile commands. The prefix affects internal dependency references only; a package's own `version` field is always written bare. See [Python and Go version writing](#python-and-go-version-writing) for ecosystems that have no built-in version writer. `format` and `regex` entries do not accept `prefix`.

For a package-owned typed entry, a dependency field such as `fields = ["dependencies"]` selects that package's native manifest name by default; it does not update every dependency in the field. Entries run when their owning package releases. A `name` override accepts a configured package id, resolved to its native manifest name, or a literal native name. Dependency references use the selected dependency's planned release version; selecting another package does not stamp it with the owner's version. The selected dependency must also be in the release plan.

For example, suppose `core` has native npm name `@acme/core`, and both `packages/api/package.json` and `deploy/package.json` contain an `@acme/core` dependency:

```toml
[ecosystems.npm]
dependency_version_prefix = "~"

[package.core]
path = "packages/core"
type = "npm"
versioned_files = [
	# Override native synchronization in this registered package manifest.
	{ path = "packages/api/package.json", type = "npm", fields = ["dependencies"] },
	# The configured id resolves to @acme/core; this entry overrides the default.
	{ path = "deploy/package.json", type = "npm", fields = ["dependencies"], name = "core", prefix = "=" },
]

[package.api]
path = "packages/api"
type = "npm"
```

Releasing `core` at `1.2.3` writes `~1.2.3` in the API manifest and `=1.2.3` in the deployment manifest. Dependency-only entries preserve each file's own root `version`. Paths are workspace-relative. Run `monochange preview --format json` and inspect `changed_files`, then `monochange preview --diff` to confirm the selected key, prefix, and version before preparation.

Use `format` for structured files that should not receive ecosystem-specific handling:

```toml
[package.core]
path = "crates/core"
versioned_files = [
	{ path = "metadata.json", format = "json", fields = ["release.version"] },
	{ path = "tools.toml", format = "toml", fields = ["tool.sdk.version"] },
	{ path = "pubspec-overrides.yaml", format = "yaml", fields = ["metadata.sdkVersion"] },
	{ path = ".env", format = "env", fields = ["VERSION"] },
]
```

`format` accepts `json`, `toml`, `yaml`, `yml`, and `env`. `fields` is required and must name every value to update; monochange infers no defaults in format mode. JSON, TOML, YAML, and YML fields use dot-separated paths. Env fields use exact keys and update existing `KEY=value` or `export KEY=value` lines. Format entries cannot set `type` or `regex`.

Use `regex` to stamp plain text such as README badges and install scripts. The pattern must contain a named `version` capture group, and `path` may be a glob:

```toml
[package.core]
path = "crates/core"
versioned_files = [
	# A download link in the README.
	{ path = "README.md", regex = 'https://example\.com/download/v(?<version>\d+\.\d+\.\d+)\.tgz' },
	# A shields.io version badge.
	{ path = "README.md", regex = 'img\.shields\.io/badge/version-(?<version>\d+\.\d+\.\d+)-blue' },
]

[ecosystems.cargo]
versioned_files = [
	# A workspace-wide version constant in Rust source.
	{ path = "crates/constants/src/lib.rs", regex = 'pub const VERSION: &str = "(?<version>\d+\.\d+\.\d+)"' },
]
```

Regex entries cannot set `type`, `prefix`, `fields`, or `name`, because they operate on raw text.

### Python and Go version writing

Native manifest version fields are rewritten automatically for Cargo (`Cargo.toml`), npm (`package.json`), and Dart (`pubspec.yaml`). Python and Go have no built-in manifest version writer, so a release can plan a new version and rewrite internal dependency constraints while leaving the package's own version untouched unless you configure it.

**Python**: `pyproject.toml` `[project].version` or Poetry `[tool.poetry].version` is only rewritten when a typed `versioned_files` entry for that file lists `version` in `fields`:

```toml
[package.acme-insight]
path = "packages/insight"
type = "python"

[[package.acme-insight.versioned_files]]
path = "packages/insight/pyproject.toml"
type = "python"
fields = ["version"]
```

Without that entry, `monochange prepare` plans the new version and rewrites internal dependency references such as `acme-insight>=0.5.3` in dependent manifests, but the package's own version stays at its old value. A bare string entry such as `versioned_files = ["packages/insight/pyproject.toml"]` does not write `version`; `fields` must name it explicitly, the same rule every `versioned_files` entry follows. PEP 621 takes precedence when both tables exist; dynamic versions remain externally owned. Verify that the preview's `changed_files` includes the expected `pyproject.toml` and that its diff changes the intended version. An empty write list can reveal a missing writer even when the release plan computes a new version.

**Go**: a module's own version is not stored in `go.mod`, so there is no manifest field to write. A `go` package resolves its baseline from release tags, so set `tag = true` and provide `initial_version` as a fallback when no matching tag exists. Inspect local tags with `git tag --list` before selecting release ids. For an existing `core/v1.2.0` tag and native module path `github.com/acme/core`, preserve the namespace with:

```toml
[package.core]
path = "core"
type = "go"
tag = true
version_format = "namespaced"
initial_version = "1.2.0"
```

The configured release id and native Go module path serve different purposes. `namespaced` uses the release owner id, so changing it to the full module path changes the tag prefix. Group membership can also change the release owner. Verify the resolved baseline and preview `tag_name`, rather than accepting a version supplied by the fallback. Intra-workspace `require` directives are rewritten to the released version during release preparation when the required module path matches a workspace package name. The Go toolchain refreshes `go.sum` through the inferred `go mod tidy` lockfile command rather than through monochange directly.

## Ecosystem settings

```toml
[ecosystems.cargo]
enabled = true
roots = ["crates"] # restricts Cargo discovery to manifests under these directories
exclude = ["crates/experimental/**"] # omits Cargo manifests matching these globs
dependency_version_prefix = "^"
versioned_files = ["Cargo.toml"]
lockfile_commands = [
	# `cwd` is relative to the workspace root; `shell` is false, true, or a shell path.
	{ command = "cargo generate-lockfile" },
]

[ecosystems.npm]
enabled = true
roots = ["packages"]
lockfile_commands = [
	{ command = "pnpm install --lockfile-only", cwd = "packages/web" },
	{ command = "npm install --package-lock-only", cwd = "packages/internal", shell = true },
]
```

Each `lockfile_commands` entry is a table with `command`, optional `cwd`, and optional `shell`. A bare string is rejected. `shell = false` runs the executable directly, `shell = true` runs through `sh -c`, and `shell = "bash"` uses that binary.

`monochange discover` is the raw inventory: it honors `[ecosystems.*]` discovery settings — `enabled = false` skips the ecosystem, `roots` restricts it to the listed directories, and `exclude` globs remove matching manifests. Packages outside every root still need explicit `[package.*]` entries to be owned by release planning:

```toml
[ecosystems.npm.auto_discover]
include = ["packages/*"]
exclude = ["packages/internal/*"]
```

Auto-discovery `include` and `exclude` govern which packages are registered in the resolved configuration shown by `monochange config`. They do not remove explicit package entries. To narrow an adoption produced by `init`, edit its generated `[package.*]` tables and group membership as well as any auto-discovery settings; merely setting `exclude` leaves the explicit registrations in place. Verify ownership with `monochange config --format json`, and use `discover` to inspect the wider inventory.

Configuring `lockfile_commands` for an ecosystem replaces monochange's built-in direct lockfile rewrite for that ecosystem, so the commands own lockfile refresh entirely.

Python lockfiles use native package-manager commands: `uv.lock` infers `uv lock`, and `poetry.lock` infers `poetry lock`. Poetry 2 preserves existing locked versions by default; do not add its removed `--no-update` option. Unknown Python lockfiles are skipped. Explicit Python `lockfile_commands` replace the inferred commands.

## Rust semantic compatibility

Cargo packages can opt into cargo-semver-checks when `change classify` runs at the semantic detection level:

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
name = "wasm"
feature_mode = "none"
features = ["wasm"]
target = "wasm32-unknown-unknown"
```

`feature_mode` accepts `default`, `all`, `none`, or `heuristic`. Use `baseline_features` and `current_features` instead of `features` when a feature was renamed and each endpoint needs a different name. Matrix names must be unique, the matrix allows 1 to 16 cells, and each cell's timeout is 1 to 1800 seconds. This table is rejected for non-Cargo ecosystems.

The matrix runs only during `monochange change classify --detection-level semantic`. It executes Cargo builds, including build scripts and procedural macros, so do not enable it for untrusted code running with elevated credentials.

## Publishing settings

```toml
[ecosystems.npm.publish]
enabled = true
mode = "builtin" # "builtin" or "external"
registry = "npm"
trusted_publishing = true
fail_on_duplicate = false # fail instead of skipping an already-published version

[ecosystems.npm.publish.timeout]
timeout_seconds = 300 # 0 disables the per-package publish timeout
retries = 2 # retries after a timeout before marking the package failed

[ecosystems.npm.publish.rate_limits]
enforce = true # block a publish run that exceeds one registry window

[ecosystems.npm.publish.placeholder]
readme_file = "docs/web-placeholder.md" # workspace-relative placeholder README

[package."@acme/private-tool"]
path = "tools/private-tool"
type = "npm"
# Version this package but never publish it.
publish = { enabled = false }

[package."@acme/custom-registry"]
path = "packages/custom-registry"
type = "npm"
# Keep planning and release records, but let another CI job publish.
publish = { enabled = true, mode = "external" }
```

`placeholder.readme` and `placeholder.readme_file` are mutually exclusive, and validation rejects setting both.

Package-level publish settings override the ecosystem defaults, so configure shared trusted-publishing and attestation policy once on the ecosystem. `trusted_publishing` is either a boolean or a table, never both, so the table form already enables it:

```toml
[ecosystems.npm.publish.trusted_publishing]
repository = "acme/widgets"
workflow = "publish.yml"
environment = "publisher"

[package.cli]
path = "packages/cli"
type = "npm"
# Publish this package through a different workflow.
[package.cli.publish.trusted_publishing]
workflow = "publish-cli.yml"

[package.legacy]
path = "packages/legacy"
type = "npm"
# Opt this package out of trusted publishing entirely.
[package.legacy.publish]
trusted_publishing = false
```

Use the boolean shorthand when monochange should infer the repository, workflow, and environment from the GitHub Actions context:

```toml
[ecosystems.npm.publish]
trusted_publishing = true
```

`publish.attestations.require_registry_provenance` is separate from `trusted_publishing`: enable trusted publishing, then require registry-native provenance where the ecosystem supports it.

```toml
[ecosystems.npm.publish.attestations]
require_registry_provenance = true

[package.legacy]
path = "packages/legacy"
type = "npm"

# Use the table form rather than `publish = { ... }` when a nested table such as
# `attestations` also needs to be set, because an inline table cannot be extended.
[package.legacy.publish]
enabled = true
mode = "external"

# This package publishes outside monochange, so the requirement does not apply.
[package.legacy.publish.attestations]
require_registry_provenance = false
```

Only npm and JSR treat provenance as enforceable. PyPI, crates.io, pub.dev, Go proxy, CocoaPods trunk, and Maven Central reject this requirement because monochange cannot verify equivalent registry-native attestations for those flows.

Built-in publishing targets the canonical public registry for each ecosystem: Cargo to `crates.io`, npm to `npm`, Dart/Flutter to `pub.dev`, Python to `pypi`, Go modules to a proxy via VCS tags, CocoaPods to `cocoapods_trunk`, and Gradle to `maven_central`. Swift and GitHub Actions publish via git tags and provider releases. Use `mode = "external"` for private registries and custom release jobs.

## Changelog configuration

```toml
[defaults.changelog]
path = "{{ path }}/CHANGELOG.md"
format = "keep_a_changelog"
initial_header = """
# Changelog

All notable changes to this project will be documented in this file.
"""

[changelog.types]
feat = { bump = "minor", section = "features", description = "New user-facing functionality" }
fix = { bump = "patch", section = "fixes", description = "Bug fixes" }
docs = { bump = "none", section = "docs", description = "Documentation only" }

[changelog.sections]
features = { heading = "Features", priority = 20 }
fixes = { heading = "Fixes", priority = 30 }
docs = { heading = "Documentation", priority = 40 }
```

A type's `section` references a section id, such as the built-in `feat` or `fix`, or a custom id declared under `[changelog.sections]`. Display headings such as `Added` or `Fixed` are labels, not ids: declare `added = { heading = "Added", priority = 20 }` before using `section = "added"`. Types and sections inherit built-in definitions, so they do not need restating when no override is required.

`initial_header` is rendered only when a changelog file is created from empty content. Existing preambles are preserved. Section `priority` decides ordering and how the changelog collapses low-priority sections:

```toml
[changelog.section_thresholds]
# Collapse sections whose priority is at or above this value.
collapse = 40
# Omit sections whose priority is above this value. Must be at least `collapse`;
# it defaults to the maximum, so setting `collapse` alone is valid.
ignored = 60
```

Style options control how entries render:

```toml
[changelog.style]
# "inline" (default), "blockquote", "plain", or "omit".
metadata_style = "inline"
# Prefix each package label with a colored symbol for its bump.
package_bump_symbols = true
# "after_heading" (default) or "after_change".
package_label_placement = "after_heading"
# "inline" (default), "badge", or "omit".
package_label_style = "inline"
# "blank_line" (default), "thematic_break", or "none".
section_separator = "blank_line"
# "details" (default) wraps collapsed sections in HTML details, "plain" does not.
collapsed_section_style = "details"
```

Use `[changelog.release_notes]` to override any of those for hosted release notes without changing the changelog file:

```toml
[changelog.release_notes]
metadata_style = "omit"
```

### Release-note streams and outputs

Streams separate wording for different audiences without changing changeset syntax. The `default` stream always exists, so only additional audiences need declaring:

```toml
[changelog.streams.user]
description = "Product release notes"

[changelog.types.native]
bump = "major"
section = "breaking"

[changelog.types.app_feature]
bump = "minor"
section = "feat"
stream = "user"

[changelog.outputs.user]
stream = "user"
format = "json"
mode = "release"
path = "{{ path }}/release-notes/{{ version }}.json"
targets = ["app"]

[source.releases]
source = "monochange"
changelog_output = "user"
```

Each changeset file resolves to exactly one stream. When one implementation needs both developer detail and user-facing wording, write two changesets rather than mixing audiences in one file, then run a release preview (`monochange preview --format json`, `monochange prepare --dry-run`, or `monochange step prepare-release --dry-run`) to catch a file whose targets cross streams. `monochange step validate` and `monochange check` validate configuration and target resolution but do not detect mixed-stream files.

Stream and output ids must start with a lowercase letter and contain only lowercase letters, digits, and underscores. Use `user_notes`, not `user-notes`. The same identifier rule applies to type and section keys.

`[changelog.outputs.<id>]` supports `stream`, `targets`, `path`, `format`, `mode`, and `initial_header`. Formats are `monochange`, `keep_a_changelog`, `json`, and `text`; JSON and text require `mode = "release"`, while `append` maintains a cumulative Markdown file. A package or group changelog is the implicit output named `default`.

A mobile repository can use a major `native` type to require app-store binaries and a minor `app_feature` type for patch-deliverable features. Decide from the configured type rather than from file names, then confirm the choice in the dry-run manifest.

## Package CLI registration

A package that ships a CLI can register it under `[package.<id>].cli`. Registration is additive: library and registry surface analysis continues unchanged, and change classification additionally diffs the CLI's command surface against a committed baseline.

```toml
[package.monochange]
path = "crates/monochange"
cli = { name = "monochange", snapshot = "monochange snapshot --view index" }
```

- `name` is the binary name users invoke. It also names the committed baseline at `.monochange/cli-snapshots/<name>.json` and must be unique in the workspace.
- `snapshot` is required and names a command that prints a normalized command-surface snapshot JSON document on stdout. It accepts a string or a table with `command`, `cwd`, and `shell`.

Refresh the baseline during release preparation with `monochange snapshot --package <id> --save`, and inspect registrations with `monochange snapshot --list`.

Rust and clap CLIs get the document from `monochange snapshot --view index`. For TypeScript, Python, Go, and Dart CLIs, an emitter script maps the framework's command metadata into the same shape described by the schema at <https://monochange.github.io/monochange/schemas/command-snapshot.schema.json>. Two fields are fixed by that contract: `kind` is always `"cli-surface"`, and `schema_version` must match the version this monochange build supports. The validator rejects unknown fields, so a misspelled field fails rather than silently dropping data. When a framework exposes no structured metadata, help-text inference works but must be marked `"confidence": "low"`.

Classification then reports command-surface breaks instead of unclassified changes, proposing `major` for removed commands or options and `minor` for additions. Skip the comparison with `--skip-cli-snapshots` or `MONOCHANGE_SKIP_CLI_SNAPSHOTS=1`.

## Custom CLI workflows

A `[cli.<name>]` table creates `monochange run <name>` in that repository. These workflows compose built-in steps with local shell commands, input defaults, dry-run behavior, and CI guards.

```toml
[cli.change]
help_text = "Create a changeset"
inputs = [
	{ name = "package", type = "string_list", required = true },
	{ name = "bump", type = "choice", choices = ["none", "patch", "minor", "major"], default = "patch" },
	{ name = "reason", type = "string", required = true },
	{ name = "type", type = "string" },
]
steps = [
	# Command inputs are not inherited. List every input this step should see.
	{ name = "create change file", type = "CreateChangeFile", inputs = ["package", "bump", "type", "reason"] },
]

[cli.release]
help_text = "Prepare versioned package files"
inputs = [
	{ name = "format", type = "choice", choices = ["text", "markdown", "json"], default = "text" },
	{ name = "refresh", type = "boolean", default = false },
]
steps = [
	{ name = "plan release", type = "PrepareRelease", inputs = ["format"] },
	# `when` reads the same explicit input context, so `refresh` must be listed above.
	{ name = "refresh lockfiles", type = "Command", command = "pnpm install --lockfile-only", when = "{{ inputs.refresh }}" },
]
```

Name workflow commands after user intent (`change`, `release`, `publish-check`) rather than implementation detail, and expose safe dry-run or JSON-producing workflows for automation.

Step inputs accept native TOML literals. Booleans stay booleans and are stringified when the step runs, and numbers are coerced at parse time, so `{ jobs = 4 }` and `{ jobs = "4" }` are equivalent:

```toml
[[cli.release.steps]]
name = "publish"
type = "Command"
command = "npm publish --jobs {{ inputs.jobs }}"
inputs = { jobs = 4, dry_run = true }
```

Add an `interactive` boolean input and pass it to a `Command` step when the command needs to own the terminal. The step inherits stdio for that run, so prompts and terminal UIs work:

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

Interactive steps capture no output, so `steps.<id>.stdout` and `steps.<id>.stderr` stay empty and downstream steps cannot read what the command printed.

## Branch-level overrides (`.monochange/overrides.toml`)

Commit `.monochange/overrides.toml` on a release or prerelease branch (such as `next` or `release/1.x`) to override `[prerelease]`, `[source.pull_requests]`, or `[source.releases]` without modifying `monochange.toml` on `main`. `monochange` merges `.monochange/overrides.toml` automatically when loading workspace configuration. Never gitignore `.monochange/overrides.toml`.

## Custom version schemes and values

For repositories that need build numbers, calendar/date templates, or computed values alongside SemVer, declare `[version_scheme.<id>]` and `[values.<id>]` tables in `monochange.toml` (for example `counter` or `hash` values stamped into manifests via `versioned_files`). Inspect resolved schemes with `monochange config --format json`.

## Frozen release cuts and conditional CI

- Configure frozen release cuts under `[source.pull_requests]` (`strategy = "cut"`, `[source.pull_requests.cut]`, `[source.pull_requests.sync]`); see [release-workflows.md](./release-workflows.md).
- Configure conditional CI gating under `[ci]` (`default`, `rigor`, `model`, `[ci.run_everything]`, `[ci.ignore]`, `[ci.jobs.<id>]`); see [ci-gatekeeper.md](./ci-gatekeeper.md).

## Formatting

Run `monochange format` after editing the file. It keeps comments and the document header, orders top-level sections, sorts `[package.*]`, `[group.*]`, `[cohort.*]`, `[version_scheme.*]`, `[ecosystems.*]`, and `[cli.*]` tables by id, sorts group packages and cohort members, and leaves CLI workflows at the end. Use `monochange format --check` in CI to fail when the file needs formatting without rewriting it.

Validate custom workflows with `monochange step validate` and inspect them with `monochange help`.
