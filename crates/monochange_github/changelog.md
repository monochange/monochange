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

## [0.27.1](https://github.com/monochange/monochange/releases/tag/v0.27.1) (2026-12-27)

### 🚀 Feature

#### Find the open frozen cut of one release cohort

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1014](https://github.com/monochange/monochange/pull/1014)

`find_active_cohort_cut_pull_request` returns the open cut of a single cohort, with metadata that was checked against the pull request. Cuts of other cohorts no longer get in the way, even when they have the same version:

```rust
use monochange_core::cohort::CohortSelector;
use monochange_github::find_active_cohort_cut_pull_request;

let cohort = CohortSelector::named("backend")?;

if let Some(cut) = find_active_cohort_cut_pull_request(&source, &cohort).await? {
	println!("#{} is cut {}", cut.pull_request.number, cut.metadata.cut.cut_id);
}
```

`source` must hold the cohort's effective settings. Pass `CohortSelector::Default` for the `default` cohort, or for a workspace without `[cohort.*]`.

The lookup reads every page of open pull requests and never writes. It ignores forks, other cohorts, and rolling release pull requests. It returns an error, not `None`, when:

- the cohort has more than one open cut.
- the metadata is missing, malformed, or names another cohort.
- the metadata does not match the pull request's head and base or the configured source branch.
- the branches do not fit the cohort's `cut.branch_template`, for example because the template changed after the cut was opened.

Do not open a new cut after an error.

`{{ cohort }}` and `{{ cut_id }}` in the template are compared exactly. Cut metadata does not record the values of `{{ tag }}`, `{{ version }}`, `{{ major }}`, and `{{ minor }}`, so for those only the form and the surrounding text are checked. The lookup also does not check who created the cut, or that `cut_base_commit` is where the frozen base was created.

`find_active_cut_pull_request` is unchanged.

#### Check whether a cohort's release pull request can stay as it is

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1006](https://github.com/monochange/monochange/pull/1006)

`find_current_cohort_pull_request` asks GitHub whether publishing a rolling cohort's release request would change anything. It returns the number of the open pull request to leave alone, or `None` when the request has to be published as usual:

```rust
let current = find_current_cohort_pull_request(&source, &request, &cohort, Some(&base_sha)).await?;

if let Some(number) = current {
	println!("release pull request #{number} is up to date");
} else {
	publish_release_pull_request(&source, root, &request, &paths, false, false).await?;
}
```

`request` must be rendered from the current base branch and carry the cohort's fingerprint. A pull request qualifies only when all of these hold:

- it is the only open pull request between the two branches, is not a draft, and comes from the same repository.
- its title and body equal the request's, it has the requested labels, and auto-merge is on exactly when requested.
- its head is a single commit with the requested message.
- GitHub reports it as mergeable, with the merge state `CLEAN`, `UNSTABLE`, or `BLOCKED`. A pull request that is waiting for a required check or review is `BLOCKED`, so its checks can finish while the base branch moves.
- no branch protection rule or ruleset requires it to be up to date with the base branch.
- the base branch is still at `base_sha`, if you pass one.

Anything else, including missing data, returns `None`. That covers these cases too:

- GitHub has not computed the merge state yet, which is common right after a push to the base branch.
- the base branch has a branch protection rule whose details the token cannot read.
- the base branch has more than 100 ruleset rules.

An `Err` means that GitHub could not be asked, not that the pull request is up to date.

The files in the head commit are not compared, so a commit that was amended by hand but kept its message is not detected.

The lookup sends one GraphQL query and never writes. `publish_release_pull_request` and `OpenReleaseRequest` behave as before.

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

#### Read an explicitly numbered cohort cut pull request

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1024](https://github.com/monochange/monochange/pull/1024)

`find_active_cohort_cut_pull_request_by_number` reads one open frozen release cut by pull request number, using the cohort's effective settings to validate its cut metadata and branches:

```rust
use monochange_core::cohort::CohortSelector;
use monochange_github::find_active_cohort_cut_pull_request_by_number;

let candidates = vec![(CohortSelector::named("backend")?, backend_source)];
let cut = find_active_cohort_cut_pull_request_by_number(&source, 42, &candidates).await?;
```

The lookup sends one `GET /repos/{owner}/{repo}/pulls/{number}` request, apart from retries, and never writes. It checks the returned number, requires an open pull request from the configured repository, and runs the existing strict cut validation against each candidate whose effective `strategy = "cut"`. Rolling cohorts are ignored. Every candidate must use the same provider and repository as `source`.

It returns an error instead of falling back when the pull request is missing, closed, from a fork, reports another number, has invalid or conflicting metadata, matches no configured cut, or matches more than one candidate. Errors do not include the pull request body. `find_active_cohort_cut_pull_request` and the paginated single-cohort lookup are unchanged.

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

### 🐛 Fixed

#### Paginate the active cut pull request lookup

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #985](https://github.com/monochange/monochange/pull/985)

`find_active_cut_pull_request` now requests open pull requests 100 at a time and keeps paging until it finds the matching open cut PR or reaches the last page. Previously it read only the first 50 open pull requests, so a repository with more than 50 open PRs could miss its active cut and open a duplicate cut branch.

The branch-prefix and cut-metadata matching rules are unchanged. The lookup still stops as soon as it finds the first match, now including matches beyond the first page.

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

## [0.27.0](https://github.com/monochange/monochange/releases/tag/v0.27.0) (2026-12-14)

### 🐛 Fixed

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

## [0.26.0](https://github.com/monochange/monochange/releases/tag/v0.26.0) (2026-12-10)

### 🚀 Feature

#### Mark SemVer prereleases per target on hosted releases and publish npm dist-tags

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #949](https://github.com/monochange/monochange/pull/949)

Mixed releases that ship both stable versions (such as `1.0.1`) and prerelease versions (such as `2.0.0-rc.1`) in the same manifest now set prerelease metadata per release target instead of relying only on a single repository-wide setting:

- **GitHub, Gitea, and Forgejo (`build_release_requests`)**: sets `prerelease = true` whenever either `[source.releases].prerelease = true` or `target.version` is a SemVer prerelease, leaving stable targets in the same manifest marked as stable releases.
- **npm and pnpm publishing (`build_npm_release_publish_command`)**: passes `--tag <dist-tag>` for SemVer prerelease versions using the leading non-numeric prerelease identifier (e.g. `2.0.0-rc.1` → `--tag rc`, `0.1.0-alpha.0` → `--tag alpha`, numeric-only `1.0.0-0` → `--tag next`), preventing prereleases from accidentally replacing npm's `latest` dist-tag.

### 🐛 Fixed

#### Revamp CLI help, MCP descriptions, bundled agent skill, and MDT crate docs

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #958](https://github.com/monochange/monochange/pull/958)

Reorganizes and validates the CLI, MCP server, bundled agent skill, and Rust crate documentation against current workspace behavior from shared `mdt` templates:

- **Self-sufficient CLI help and MCP guidance**: Updates root and subcommand `--help` text (`cli.rs`, `cli_after_long_help.md`) and `monochange mcp` tool descriptions (`mcp.rs`) to document all supported ecosystems, the 12 MCP tools, the `skip_cli_snapshots = true` safety boundary, and offline skill commands (`monochange skill`, `monochange skill read <topic>`).
- **Complete 24-file bundled agent skill**: Expands `@monochange/skill` and `crates/monochange/skill/` with dedicated modules for ecosystems (`ecosystems`), MCP integration (`mcp`), rolling/cut release workflows (`release-workflows`), conditional CI gating (`ci-gatekeeper`), and product feedback components (`feedback`), alongside refreshed agent-grade examples (`mixed-workspace`, `mcp-and-ci`).
- **Unified MDT crate documentation**: Moves all publishable crates from `#![doc = include_str!("crate_docs.md")]` to direct `//!` module doc comments synchronized with crate `readme.md` files via `.templates/crates.t.md`, cleans superfluous inline comments, and fixes misplaced rustdoc comments in `monochange_go` and `xtask`.

## [0.25.0](https://github.com/monochange/monochange/releases/tag/v0.25.0) (2026-12-04)

### 🐛 Fixed

#### Accelerate GitHub release-cut lookups, tag creation, and branch ancestry checks

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #942](https://github.com/monochange/monochange/pull/942)

- **Single-query GitHub green-commit lookup**: Replace the sequential 41-request REST loop in `monochange_github::lookup_latest_green_commit` with a single GraphQL `statusCheckRollup` query and cache `gh auth token` per `PATH`.
- **Batched git tag and branch operations**: Batch tag resolution via `git for-each-ref`, batch tag creation and floating-tag moves via `git update-ref --stdin`, replace per-branch ancestry checks with `git for-each-ref --contains`, and avoid redundant release-record discovery during `tag-release`.
- **Parallelized release-cut & sync orchestration**: Parallelize independent git/GitHub checks in `prepare-release`, `sync-release`, and sticky banner updates, skip no-op banner `PATCH` requests, and filter `affected-packages --verify` semantic analysis to requested packages.

## [0.24.0](https://github.com/monochange/monochange/releases/tag/v0.24.0) (2026-12-03)

### Changed

#### No package-specific changes were recorded; `monochange_github` was updated to 0.24.0 as part of group `main`.

## [0.23.0](https://github.com/monochange/monochange/releases/tag/v0.23.0) (2026-11-28)

### 🚀 Feature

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

- **No package-specific changes were recorded; `monochange_github` was updated to 0.22.1 as part of group `main`.**

## [0.22.0](https://github.com/monochange/monochange/releases/tag/v0.22.0) (2026-11-25)

### 🐛 Fixed

#### Keep GitHub release notes and release PRs within body limits

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #880](https://github.com/monochange/monochange/pull/880)

Large release notes now retain metadata and whole entries up to GitHub's 125,000-character limit, reserving room for a link to the complete changelog at the release tag. Smaller notes remain unchanged. Entries that cannot fit are omitted whole. Non-Markdown formats fall back to the changelog link.

Release PR limits now also cover oversized target lists and changelog pointers. Those descriptions become a short continuation notice; the committed changelog files retain every detail.

No configuration is required. To choose smaller bodies:

```toml
[source.releases]
max_body_chars = 100000

[source.pull_requests]
max_body_chars = 60000
```

GitHub caps cannot be raised by configuration. Library callers can use `monochange_hosting::body_limit::bound_body(body, boundaries, notice, max_chars)` to retain complete blocks while budgeting for a continuation notice. `ProviderReleaseSettings` gains `max_body_chars: Option<usize>`; struct literals can use `..Default::default()` for the default cap.

#### Wait as long as GitHub asks before retrying rate-limited release tree writes

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #900](https://github.com/monochange/monochange/pull/900)

`monochange_github::create_release_tree` now reads GitHub's rate-limit headers when a git object write is rate limited, instead of retrying on a fixed schedule. A `retry-after` header sets the wait. Without one, an exhausted limit (`x-ratelimit-remaining: 0`) waits until `x-ratelimit-reset`. When GitHub gives no hint, the retries now wait 60, 120, and 240 seconds, because GitHub asks clients to wait at least a minute after a secondary rate limit and to back off exponentially. The previous 20 and 40 second retries came back while the limit still applied, and GitHub warns that requests sent while rate limited can get an integration banned.

If GitHub asks for a wait longer than 5 minutes, the release stops retrying and falls back to sending the release files to the monochange app, with a warning that names the requested wait:

```text
sending release file contents to the monochange app because the release tree could not be built: GitHub rate limited git object writes in owner/repo and asked for a 600s wait, longer than the 300s monochange allows (status 403: You have exceeded a secondary rate limit …)
```

## [0.21.1](https://github.com/monochange/monochange/releases/tag/v0.21.1) (2026-11-08)

### 🐛 Fixed

#### Build hosted release trees without tripping GitHub's secondary rate limit

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #861](https://github.com/monochange/monochange/pull/861)

Large hosted releases no longer fail. `monochange run release --commit --create-pr` with `MONOCHANGE_RELEASE_BACKEND=hosted` used to upload one `POST /git/blobs` request per release file. A release touching a hundred crate changelogs plus manifests and lockfiles exceeded GitHub's secondary rate limit for content creation, which is about 80 content-creating requests per minute. The resulting `403` was then reported as a missing `contents: write` permission. The fallback that sends file contents to the monochange app then ran past the 30 second provider timeout with `hosted CommitRelease request failed: error sending request for url (…/api/release-commits)`.

`monochange_github::create_release_tree` now sends UTF-8 files inline in the `POST /git/trees` request, so GitHub creates their blobs server-side and the whole release usually needs one tree request. Only non-UTF-8 files are uploaded as separate base64 blobs. Deletions (`"sha": null`) and file modes (`100644`, `100755`, `120000`) are unchanged. A release with more than 4 MiB of inline text is split into tree requests chained through `base_tree`. The GitHub Actions verified-commit path for release pull requests now also inlines its files instead of creating one blob each.

A `429`, or a `403` whose message names a rate limit, is now retried after 20, 40, and 60 seconds. If GitHub still rate limits the write, the warning names the rate limit before the release falls back to sending contents to the app:

```text
sending release file contents to the monochange app because the release tree could not be built: GitHub kept rate limiting git object writes in owner/repo after 3 retries (status 403: You have exceeded a secondary rate limit …)
```

Only a `403` without a rate-limit message still asks you to grant the job `contents: write`. The hosted `POST /api/release-commits` request now has a 5 minute timeout of its own. Other provider calls keep the 30 second `PROVIDER_HTTP_TIMEOUT`.

## [0.21.0](https://github.com/monochange/monochange/releases/tag/v0.21.0) (2026-10-22)

### Changed

#### No package-specific changes were recorded; `monochange_github` was updated to 0.21.0 as part of group `main`.

## [0.20.1](https://github.com/monochange/monochange/releases/tag/v0.20.1) (2026-10-21)

### Changed

- **No package-specific changes were recorded; `monochange_github` was updated to 0.20.1 as part of group `main`.**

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

### Changed

- **No package-specific changes were recorded; `monochange_github` was updated to 0.19.1 as part of group `main`.**

## [0.19.0](https://github.com/monochange/monochange/releases/tag/v0.19.0) (2026-10-19)

### 🐛 Fixed

#### Report per-suite lint rule counts and GitHub lookup failures without a config prefix

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #800](https://github.com/monochange/monochange/pull/800)

- `monochange_lint`: `LintProgressReporter::suite_started` now receives the number of the suite's own rules that the current selection allows, instead of every registered rule that applies to the suite's first target. Reporters that print "checking N files with M rules" now show each suite's real rule count.
- `monochange_github`: a failed review-request GraphQL lookup now returns `MonochangeError::Diagnostic` with GitHub's status and message (for example `status 401; Bad credentials` for `POST /graphql`) instead of `MonochangeError::Config("failed to batch load … GitHub")`. Callers that matched the old `config error:` text should match the diagnostic instead.
- `monochange_core`: the built-in `format` step input's help text is now `Output format for the command result`, matching every other `--format` option.

#### Link only real issues as a changeset's related issues

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #797](https://github.com/monochange/monochange/pull/797) · _Closed issues:_ [#745](https://github.com/monochange/monochange/issues/745)

GitHub changeset context recorded every `#N` in a pull request body as a related issue. Pull requests mentioned in prose, numbers from other repositories written as `repo#N`, and numbers inside code were published under "Related issues", and `CommentReleasedIssues` then posted "Released in …" on them.

`enrich_changeset_context` now asks GitHub what each referenced number is, with one `issueOrPullRequest` lookup per batch of 100 numbers, and keeps only `Issue` nodes. Each kept `HostedIssueRef` gets the issue's `title` and URL. Related issues come from the review request that introduced the changeset, so a pull request that only reformatted or reverted `.changeset/*.md` files no longer adds its references to every changeset it touched.

Reference extraction also changed:

- `repo#N` without an owner is treated as a reference to another repository and skipped, the same as `owner/other-repo#N`.
- References inside fenced code blocks and inline code spans are ignored.
- `#12abc` is no longer read as `#12`.

If the lookup fails, only references made with a closing keyword (`Closes #7`) are kept, without titles. Consumers that worked around the bug by writing full pull request URLs in descriptions can keep doing so; nothing needs to change.

## [0.18.0](https://github.com/monochange/monochange/releases/tag/v0.18.0) (2026-10-08)

### Changed

#### No package-specific changes were recorded; `monochange_github` was updated to 0.18.0 as part of group `main`.

## [0.17.1](https://github.com/monochange/monochange/releases/tag/v0.17.1) (2026-10-07)

### Changed

- **No package-specific changes were recorded; `monochange_github` was updated to 0.17.1 as part of group `main`.**

## [0.17.0](https://github.com/monochange/monochange/releases/tag/v0.17.0) (2026-10-06)

### 🐛 Fixed

#### Use the coloured monochange identity in documentation

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #749](https://github.com/monochange/monochange/pull/749)

The README, crate documentation, and guide now use the selected flowing monochange mark in violet and indigo, with matching light and dark wordmarks. Square mark-only images keep the identity readable in organization avatars, Rust documentation navigation, and browser tabs.

Existing Rust documentation image URLs remain valid and receive the new artwork when this change reaches the default branch. No API, configuration, or release behavior changes.

## [0.16.0](https://github.com/monochange/monochange/releases/tag/v0.16.0) (2026-09-30)

### 🐛 Fixed

#### Keep release pull request commits verified when the release deletes files

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #742](https://github.com/monochange/monochange/pull/742)

Repositories that set `[source.pull_requests].verified_commits = true` lost the verified release commit whenever the release removed files, which is every release that consumes `.changeset/*.md` files. GitHub rejected the tree request with `status 422; Must supply either tree.sha or tree.content`, so the provider logged `falling back to regular release pull request commit` and left the unverified git commit on the release branch.

Deleted paths are now sent to GitHub's create-tree API with an explicit `"sha": null`, which is how GitHub removes a path from the new tree, so the verified replacement commit is created and the release branch moves to it:

```json
{
	"path": ".changeset/feature.md",
	"mode": "100644",
	"type": "blob",
	"sha": null
}
```

No configuration change is needed; the next release pull request opened from GitHub Actions gets the verified commit.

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

## [0.15.0](https://github.com/monochange/monochange/releases/tag/v0.15.0) (2026-09-28)

### 💥 Breaking Change

#### Merge grouped release notes into one deduplicated change list

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #725](https://github.com/monochange/monochange/pull/725) · _Related issues:_ [#725](https://github.com/monochange/monochange/issues/725)

Grouped releases rendered one section per member package, so a change shared by several packages was printed once per package under a repeated `## Features` heading. A group release now lists every change once, in its configured section, with the packages it affects named in the entry itself.

The `[changelog.style].package_label_placement` setting and its `release_notes` override are removed. Packages are always metadata about a change, rendered as a `_Packages:_` line directly above the `_Owner:_` line, so the single-package inline form (`- 🟠 **pkg**: summary`) and the `after_heading`/`after_change` values no longer exist. Remove the key from `monochange.toml`; the strict config parser rejects the unknown field.

```toml
[changelog.style]
# Remove this key; package labels are always rendered above the owner line.
# package_label_placement = "after_heading"
```

Affected packages keep their per-package bump symbols, so a merged entry still shows which package was major and which was minor. A compact entry keeps the package line beside the bullet text:

```markdown
## Fixes

- **Fix shared bug.** _Packages:_ 🟠 _core_, 🟢 _cli_ _Owner:_ @ifiokjr · _Review:_ [PR #725](https://github.com/monochange/monochange/pull/725)
```

An expanded entry — a breaking change, or any change whose body has a code block or several paragraphs — renders the package line directly beneath its heading, above the explanation:

```markdown
### Split the release note renderer

_Packages:_ 🔴 _core_, 🟠 _app_, 🟢 _cli_ _Owner:_ @ifiokjr · _Review:_ [PR #725](https://github.com/monochange/monochange/pull/725)

One changeset targets three packages with three different change types, so the group release publishes it once in the breaking section.
```

The group `include` filter is unchanged for changelog files: `include = ["app"]` still curates the committed changelog. A provider release body is no longer derived from that filtered file, so a filter that hides internal notes from a changelog cannot publish a release that claims nothing happened. The `uncovered_member_changelogs`, `grouped_member_release_body`, and `push_member_changelogs` helpers are deleted from `monochange_hosting` and their duplicate in `monochange_github`.

The published configuration contract changed, so the schemas advance to `v0.8`; the `0.7` → `0.8` migration edge accepts existing release records unchanged.

### 🚀 Feature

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

### 🐛 Fixed

#### Use h2 sections without version titles in provider release bodies

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #725](https://github.com/monochange/monochange/pull/725) · _Related issues:_ [#725](https://github.com/monochange/monochange/issues/725)

Provider release bodies duplicated the release title (`## <version>`) that already ships as the release `name`, and rendered sections as `###` with expanded entries as `####`.

The body now drops the version title header and promotes one level to match knope-style releases where the body starts at `## <section>`:

```markdown
Before (body duplicated the release name):

## sdk 1.2.0 (2026-04-06)

Group summary

### Features

- group feature

After (title lives in the release name, body starts at h2):

Group summary

## Features

- group feature
```

The release `name` is unchanged and still includes the date by default. Grouped fallbacks also drop the title and the member wrapper, listing each member package as an h2 section with its own h3 subsections. Changelog files keep the version title and h3 sections.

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

## [0.14.0](https://github.com/monochange/monochange/releases/tag/v0.14.0) (2026-09-19)

### Changed

#### No package-specific changes were recorded; `monochange_github` was updated to 0.14.0 as part of group `main`.

## [0.13.0](https://github.com/monochange/monochange/releases/tag/v0.13.0) (2026-09-13)

### Changed

#### No package-specific changes were recorded; `monochange_github` was updated to 0.13.0 as part of group `main`.

## [0.12.0](https://github.com/monochange/monochange/releases/tag/v0.12.0) (2026-09-12)

### 🚀 Feature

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

### 🐛 Fixed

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

## [0.11.1](https://github.com/monochange/monochange/releases/tag/v0.11.1) (2026-09-10)

### 🐛 Fixed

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

#### Ship crate_docs.md in published crate tarballs

These crates embed their crate-level docs from `src/crate_docs.md` through `include_str!`, but their explicit `package.include` lists only covered `*.rs` files, so `cargo package` built tarballs whose `lib.rs` referenced a missing file. The 0.11.0 crates.io rollout failed at `monochange_core` with `couldn't read src/crate_docs.md` and every crate ordered after it went unpublished; a `cargo publish` of any of these crates failed deterministically.

Each manifest now includes the file:

```toml
include = ["src/**/*.rs", "Cargo.toml", "src/crate_docs.md", "readme.md"]
```

A `packaging_manifests` integration test fails CI when a crate embeds `src/crate_docs.md` without shipping it, so this class of publish failure cannot land again.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #678](https://github.com/monochange/monochange/pull/678)

## [0.11.0](https://github.com/monochange/monochange/releases/tag/v0.11.0) (2026-09-09)

### 🐛 Fixed

#### refresh docs and validate doc samples in tests

Every crate's crate-level docs (lib.rs doc comments) now come from the same shared mdt block that feeds its readme, so the two surfaces can no longer drift. Crate docs that had fallen behind the code were rewritten: `monochange_analysis` documents the semantic-analyzer architecture, `monochange_lint` documents the real `Linter`/`lint_workspace` API instead of removed entry points, `monochange_linting` carries the authoring guidance, `monochange_graph` documents the current `build_release_plan` signature with `bump_propagation`, and the `monochange_go`/`monochange_python` intros match the actual adapters.

Documentation samples that declare a complete `monochange.toml` are now validated in tests against the real configuration loader, which caught and fixed several stale samples: the removed `[release_notes]`/`change_templates`/`extra_changelog_sections` options were replaced with the current `[changelog]` API, knope-migration samples no longer use the unsupported `dependency` versioned-file syntax, and `monochange step placeholder-publish` invocations dropped the removed `--from`/`--output` flags.

Command references now distinguish `monochange versions sync` from the read-only `versions list` (and mention the deprecation of bare `monochange versions`), the `publish-packages` reference documents `--all`, `--stream-output`, and `--fail-on-duplicate`, the `comment-released-issues` reference documents `--from-ref` and `--auto-close-issues`, the retarget-release reference no longer documents a `format` input the step does not accept, and the knope-migration and `init --provider` claims now match what those commands actually generate. The skill gained the type-scoped `changesets/types/<type>` lint rules from the linting reference.

New doc-sample validation tests in `monochange_integration_tests` (`docs_code_samples.rs`) parse every fenced `toml` sample in the guide through `load_workspace_configuration`, so documentation samples fail CI when the configuration surface changes.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #656](https://github.com/monochange/monochange/pull/656)

## [0.10.0](https://github.com/monochange/monochange/releases/tag/v0.10.0) (2026-09-03)

### 🚀 Feature

#### select the changelog output used for hosted releases

Hosted release providers can now publish a configured changelog output instead of always using the implicit developer changelog. This lets a repository keep detailed package notes for maintainers while selecting concise user-facing notes for GitHub, GitLab, Gitea, or Forgejo releases.

```toml
[source.releases]
changelog_output = "user_notes"

[changelog.outputs.user_notes]
stream = "user"
path = "release-notes/{{ id }}/{{ version }}.md"
format = "monochange"
mode = "release"
targets = ["app"]
```

The default remains `changelog_output = "default"`, preserving existing release bodies. Configuration validation rejects unknown output names, and provider rendering only falls back to an empty body when the selected stream genuinely has no notes—it never substitutes developer content from another stream.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #652](https://github.com/monochange/monochange/pull/652)

### 🐛 Fixed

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

<details>
<summary><strong>📖 Documentation</strong></summary>

#### add the monochange logo across readme, docs.rs, and the mdBook

Every published crate now renders the monochange mark on docs.rs through `html_logo_url`, and docs.rs pages use the matching favicon through `html_favicon_url`. The mark itself is a chunky lowercase `mc` monogram with a version-bump arrow in the negative space.

- the readme gains a top-level hero logo that follows the reader's theme: a light variant on light GitHub themes and a light-on-dark variant on dark themes, using the `picture` element with `prefers-color-scheme`
- the mdBook in `docs/` picks up a new `favicon.png`
- `assets/` holds the exported logo sizes (280, 512, 1024), the dark variant, and a multi-size `favicon.ico`
- a reserve mark (the navy Converge badge) is kept under `assets/reserve/` for a future rebrand

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #641](https://github.com/monochange/monochange/pull/641)

</details>

## [0.9.1](https://github.com/monochange/monochange/releases/tag/v0.9.1) (2026-08-19)

### Changed

- No package-specific changes were recorded; `monochange_github` was updated to 0.9.1 as part of group `main`.

## [0.9.0](https://github.com/monochange/monochange/releases/tag/v0.9.0) (2026-08-14)

### 🚀 Feature

#### Add GitHub CLI token fallback

GitHub release and release-request automation now resolves an API token with the precedence `GITHUB_TOKEN` > `GH_TOKEN` > `gh auth token`. When neither environment variable is set, monochange retrieves the authenticated GitHub CLI credential via `gh auth token`, so local workflows that are already signed in with `gh auth login` no longer need a manual token variable.

The Git Database commit-verification client still requires `GITHUB_COMMIT_TOKEN` or `GITHUB_TOKEN` so GitHub Actions can keep auto-signing verified commits with the web-flow GPG key.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #627](https://github.com/monochange/monochange/pull/627)

## [0.8.4](https://github.com/monochange/monochange/releases/tag/v0.8.4) (2026-07-11)

### Changed

- No package-specific changes were recorded; `monochange_github` was updated to 0.8.4 as part of group `main`.

## [0.8.3](https://github.com/monochange/monochange/releases/tag/v0.8.3) (2026-06-29)

### Changed

- No package-specific changes were recorded; `monochange_github` was updated to 0.8.3 as part of group `main`.

## [0.8.2](https://github.com/monochange/monochange/releases/tag/v0.8.2) (2026-06-18)

### 🐛 Fixed

#### Move rate-limit policy planning into publish core

Keep `monochange` as the CLI crate while moving publish rate-limit policy and window planning helpers into `monochange_publish`.

Ecosystem manifest update planning now lives in the relevant ecosystem crates with `monochange` acting as the CLI orchestrator. Hosted-source adapters now own release URL and release request planning behavior. The test helper crate also centralizes binary lookup for integration tests that need the `monochange` executable. `monochange_github` constrains the GitHub client transitive dependency set so release-job lockfile regeneration stays compatible with the pinned nightly toolchain.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #614](https://github.com/monochange/monochange/pull/614)

## [0.8.1](https://github.com/monochange/monochange/releases/tag/v0.8.1) (2026-06-09)

### Changed

- No package-specific changes were recorded; `monochange_github` was updated to 0.8.1 as part of group `main`.

## [0.8.0](https://github.com/monochange/monochange/releases/tag/v0.8.0) (2026-06-04)

### 🐛 Fixed

#### Update package documentation for the nested CLI command API

Updated generated package documentation, skill guidance, provider-facing examples, and release-record schema fixture text to refer to the new `monochange step <name>` and `monochange run <name>` command paths where those packages expose or document monochange CLI workflows.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #597](https://github.com/monochange/monochange/pull/597) · _Related issues:_ [#35](https://github.com/monochange/monochange/issues/35)

## [0.7.0](https://github.com/monochange/monochange/releases/tag/v0.7.0) (2026-06-03)

### 🐛 Fixed

#### Limit group release member changelogs to fallback notes

Group release notes now keep the group changelog focused when group-facing notes exist. Member package changelog details are only included as fallback content when the group changelog has no meaningful release notes, avoiding duplicate package changelog sections in normal group releases.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #583](https://github.com/monochange/monochange/pull/583)

## [0.6.8](https://github.com/monochange/monochange/releases/tag/v0.6.8) (2026-05-31)

### Changed

- No package-specific changes were recorded; `monochange_github` was updated to 0.6.8 as part of group `main`.

## [0.6.7](https://github.com/monochange/monochange/releases/tag/v0.6.7) (2026-05-30)

### Changed

- No package-specific changes were recorded; `monochange_github` was updated to 0.6.7 as part of group `main`.

## [0.6.6](https://github.com/monochange/monochange/releases/tag/v0.6.6) (2026-05-29)

### Changed

- No package-specific changes were recorded; `monochange_github` was updated to 0.6.6 as part of group `main`.

## [0.6.5](https://github.com/monochange/monochange/releases/tag/v0.6.5) (2026-05-29)

### Changed

- No package-specific changes were recorded; `monochange_github` was updated to 0.6.5 as part of group `main`.

## [0.6.4](https://github.com/monochange/monochange/releases/tag/v0.6.4) (2026-05-28)

### Changed

- No package-specific changes were recorded; `monochange_github` was updated to 0.6.4 as part of group `main`.

## [0.6.3](https://github.com/monochange/monochange/releases/tag/v0.6.3) (2026-05-28)

### Changed

- No package-specific changes were recorded; `monochange_github` was updated to 0.6.3 as part of group `main`.

## [0.6.2](https://github.com/monochange/monochange/releases/tag/v0.6.2) (2026-05-27)

### 🐛 Fixed

#### Refresh documentation audit coverage

Updates documentation, CLI help text, package README content, and packaged skill guidance so the documented command surface matches the current monochange CLI and release workflow behavior.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #546](https://github.com/monochange/monochange/pull/546)

#### Skip gitignored release staging paths

Release staging now skips gitignored paths before git inspection, avoiding failures on ignored symlink descendants such as FVM Flutter SDK files.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #545](https://github.com/monochange/monochange/pull/545) · _Closed issues:_ [#541](https://github.com/monochange/monochange/issues/541)

## [0.6.1](https://github.com/monochange/monochange/releases/tag/v0.6.1) (2026-05-24)

### Changed

- No package-specific changes were recorded; `monochange_github` was updated to 0.6.1 as part of group `main`.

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

#### Include member changelogs in grouped provider release notes

Provider release notes now supplement filtered or empty group changelog bodies with member package changelog entries, so grouped releases do not publish the "No group-facing notes" fallback when member packages have release notes.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #528](https://github.com/monochange/monochange/pull/528) _Introduced in:_ [`3e58d5a`](https://github.com/monochange/monochange/commit/3e58d5a0c35d55896f3b2c489c55b6cbd069c1e9)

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

### 🚀 Feature

#### Publish all configured packages

Add a `--all` flag to the PublishPackages CLI step so migration workflows can publish every configured package, including packages that were not part of the prepared release record.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #461](https://github.com/monochange/monochange/pull/461) _Introduced in:_ [`3d956cd`](https://github.com/monochange/monochange/commit/3d956cd3e34747e088add98fe0358251f388782f) _Last updated in:_ [`a485823`](https://github.com/monochange/monochange/commit/a485823190fecfeebbef996c74ee63f241b6f7d8)

## [0.4.2](https://github.com/monochange/monochange/releases/tag/v0.4.2) (2026-05-10)

### 🚀 Feature

#### Order publish plans by dependencies

Order publish plans by workspace dependencies before applying registry rate-limit windows, and run CI publishing as one dependency-ordered publish operation.

This keeps dependent packages from publishing before their internal dependencies are available and adds realistic fixture coverage for non-alphabetical cargo dependency graphs.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #364](https://github.com/monochange/monochange/pull/364) _Introduced in:_ [`67eae95`](https://github.com/monochange/monochange/commit/67eae951e6a35a9b4c7c6489e89cd4779e44234e) _Last updated in:_ [`2392845`](https://github.com/monochange/monochange/commit/2392845ec29289e3f219aca20ac343cf79ee965e)

## [0.4.1](https://github.com/monochange/monochange/releases/tag/v0.4.1) (2026-05-10)

### 🐛 Fixed

#### Update release pull request metadata on rerun

`OpenReleaseRequest` now explicitly syncs existing GitHub release pull request metadata when rerun, including refreshed body content from the latest release notes.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #449](https://github.com/monochange/monochange/pull/449) _Introduced in:_ [`5978d06`](https://github.com/monochange/monochange/commit/5978d0630a34359f7e8d634f5b7f522355a64244)

## [0.4.0](https://github.com/monochange/monochange/releases/tag/v0.4.0) (2026-05-09)

### 🚀 Feature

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

### 🐛 Fixed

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

#### Remove grouped release member summaries

Grouped release notes no longer include generated changed or synchronized member lists, keeping the release note summary focused on the group release itself.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #395](https://github.com/monochange/monochange/pull/395) _Introduced in:_ [`2d012ff`](https://github.com/monochange/monochange/commit/2d012ff900a612f4aed6e4d7034c8c876f50aeae) _Last updated in:_ [`8c6a312`](https://github.com/monochange/monochange/commit/8c6a312f2d9e7477fd7901688d878c721ba41336)

### 🧪 Testing

#### Normalize Rust unit test file layout

Move Rust unit tests into colocated `__tests__/` directories and name each file after the module under test with a `_tests.rs` suffix.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #428](https://github.com/monochange/monochange/pull/428) _Introduced in:_ [`b61cc3e`](https://github.com/monochange/monochange/commit/b61cc3e66989fd83ffb16a31568d2f46d7075216)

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

### 🐛 Fixed

#### Support verified release commits on Windows

Verified release pull-request commits now build on Windows by avoiding Unix-only file permission APIs outside Unix targets. On Unix platforms, executable files still retain executable Git blob modes; on Windows, regular file blobs use the portable 100644 mode so the GitHub release workflow can compile across macOS, Linux, and Windows.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #380](https://github.com/monochange/monochange/pull/380) _Introduced in:_ [`6e951e6`](https://github.com/monochange/monochange/commit/6e951e612624a8d1298af212ac87e72fee63697e)

## [0.3.1](https://github.com/monochange/monochange/releases/tag/v0.3.1) (2026-05-05)

### 🐛 Fixed

#### Preserve rendered changelog metadata in release records

Release records now store full changelog metadata so publish flows reconstructed from git history can use the rendered release notes instead of falling back to minimal release bodies.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #356](https://github.com/monochange/monochange/pull/356) _Introduced in:_ [`6f38c00`](https://github.com/monochange/monochange/commit/6f38c003a77fcc4a95e33ae1c344340bbcce1017)

#### Preserve configured changelog sections for scalar change types

Configured changelog types now take precedence over scalar bump names so generated release notes retain their intended sections. Local telemetry JSONL writes now append complete event lines to avoid malformed records during concurrent command runs.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #363](https://github.com/monochange/monochange/pull/363) _Introduced in:_ [`8c8c9dc`](https://github.com/monochange/monochange/commit/8c8c9dc98f6a95d2c8a2d55fb986a66c08f29312)

#### Ensure draft releases use proper title fallback

When a release manifest is reconstructed from git history (e.g. during `release-post-merge`), `rendered_title` may be empty. In that case, `build_release_requests` now falls back to `tag_name` for the release name across all providers (GitHub, GitLab, Gitea). This prevents draft releases from appearing with a generic "Draft" title and ensures they display the actual version tag instead.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #369](https://github.com/monochange/monochange/pull/369) _Introduced in:_ [`eef785e`](https://github.com/monochange/monochange/commit/eef785ee2123acca25fb5715f3487568ecaffdf0)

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

#### Verified release PR commits and heading hierarchy fix

##### Verified release PR commits

Release PR commits for GitHub now create fresh blobs and trees via the GitHub Git Database API instead of reusing the tree of the original unsigned commit. This ensures the replacement commit is properly signed and verified.

The implementation reads tracked files from disk, detects file modes (regular, executable, symlink), and creates new blobs for each file before assembling a fresh tree. It also correctly handles root commits that have no parents.

##### Heading hierarchy fix

The PR body section titles were rendering at `####` (h4), which made them siblings to individual change entries. They now render at `###` (h3), restoring the correct heading hierarchy.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #365](https://github.com/monochange/monochange/pull/365) _Introduced in:_ [`ff947f1`](https://github.com/monochange/monochange/commit/ff947f1d1f2c4d38bd16529d5b7b62c8233a66cc)

### 📦 Other

#### Resolve git identity from token for release PR commits

The `release-pr` workflow now queries the GitHub API for the authenticated user's `id`, `login`, and `name`, then constructs the standard GitHub noreply email (`{id}+{login}@users.noreply.github.com`) for `git config user.email`. This replaces the previous hardcoded `github-actions[bot]` identity, so release PR commits are properly attributed to the account that owns the `RELEASE_PR_MERGE_TOKEN`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #367](https://github.com/monochange/monochange/pull/367) _Introduced in:_ [`920bf04`](https://github.com/monochange/monochange/commit/920bf04ba34aa7050e0dc6a9be5c488c9431d085)

#### Use the current monochange CLI when publishing release tags

The publish workflow now builds the `mc` binary from the workflow commit before checking out the release tag. Publish jobs still operate on the requested release tag's files and release state, but they execute the current workflow version of `mc` so post-release publishing fixes apply when rerunning publication for an older tag.

The workflow keeps full branch and tag history available after switching to the release tag so publish-time release branch reachability checks still work. The release workflow also dispatches `publish.yml` at the current workflow commit, allowing a fixed publish workflow to publish an older release tag.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #366](https://github.com/monochange/monochange/pull/366) _Introduced in:_ [`9bb5ca9`](https://github.com/monochange/monochange/commit/9bb5ca9ca5315f60a1079a55470f7b77ff8e3ea2) _Related issues:_ [#364](https://github.com/monochange/monochange/issues/364)

## [0.3.0](https://github.com/monochange/monochange/releases/tag/v0.3.0) (2026-04-30)

### 🧪 Testing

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

### 📝 Changed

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

#### Update repository URLs

Update repository references from `ifiokjr/monochange` to `monochange/monochange`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #284](https://github.com/monochange/monochange/pull/284) _Introduced in:_ [`021a6cb`](https://github.com/monochange/monochange/commit/021a6cbc86f812a7879b211e83ced5074dccf740) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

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

#### Prefer verified GitHub release PR commits

When `[source.pull_requests].verified_commits = true`, `mc release-pr` publishes a GitHub release pull request from GitHub Actions by asking the GitHub provider to recreate the release branch commit through the Git Database API and only moves the branch when GitHub marks the replacement commit as verified.

The setting defaults to `false`. If the API commit cannot be created, is not verified, or the branch changes before the replacement lands, monochange leaves the normal pushed git commit in place and continues with the release PR flow.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #306](https://github.com/monochange/monochange/pull/306) _Introduced in:_ [`f93547d`](https://github.com/monochange/monochange/commit/f93547d919cf5bcbffe61beb675fa053307520c8) _Last updated in:_ [`b33a82d`](https://github.com/monochange/monochange/commit/b33a82d8e26da20fb2dfbb94bc5f4040c27f2c67)

## [0.2.0](https://github.com/monochange/monochange/releases/tag/v0.2.0) (2026-04-21)

### 🚀 Feature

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

### 📝 Changed

#### move crate include lists into published manifests

The published library crates in this workspace now declare their `include` file lists in each crate's own `Cargo.toml` instead of inheriting that setting from `[workspace.package]`.

**Before (`crates/monochange_core/Cargo.toml`):**

```toml
[package]
include = { workspace = true }
readme = "readme.md"
```

The package contents depended on the root workspace manifest carrying:

```toml
[workspace.package]
include = ["src/**/*.rs", "Cargo.toml", "readme.md"]
```

**After:**

```toml
[package]
include = ["src/**/*.rs", "Cargo.toml", "readme.md"]
readme = "readme.md"
```

This keeps each published crate self-contained when packaging, auditing, or updating manifest metadata and avoids relying on a shared workspace-level `include` definition for crates.io package contents.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #227](https://github.com/monochange/monochange/pull/227) _Introduced in:_ [`78af3c2`](https://github.com/monochange/monochange/commit/78af3c244a4090965b455e2879b33a160e28da77) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

#### align provider and hosting release examples with package publication metadata

The hosting/provider crates in this PR all moved together around the same outward shape change: `ReleaseManifest` now carries `package_publications`, and the provider-facing examples and compatibility fixtures now show that field consistently.

**Before:**

```rust
let manifest = ReleaseManifest {
    release_targets: vec![target],
    released_packages: vec!["workflow-core".to_string()],
    changed_files: Vec::new(),
    ..todo!()
};
```

**After:**

```rust
let manifest = ReleaseManifest {
    release_targets: vec![target],
    released_packages: vec!["workflow-core".to_string()],
    package_publications: Vec::new(),
    changed_files: Vec::new(),
    ..todo!()
};
```

`monochange_github` updates its public example to match the new manifest shape, while `monochange_hosting`, `monochange_gitlab`, and `monochange_gitea` now exercise the same field in their compatibility coverage instead of lagging behind `monochange_core`.

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) _Review:_ [PR #205](https://github.com/monochange/monochange/pull/205) _Introduced in:_ [`62801a7`](https://github.com/monochange/monochange/commit/62801a789eca1186717abc5619407d59aa4584b6) _Last updated in:_ [`2bd10ab`](https://github.com/monochange/monochange/commit/2bd10abcd34e0eca9f75cebdfafdf6347dc84ca2)

### 🔨 Refactor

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
