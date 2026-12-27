# Developer updates for monochange.dev

Release notes for website developers and operators.

## 0.8.0

### 💥 Breaking Change

#### Render projects and feedback with leptoskit and remove the WASM bundles

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #993](https://github.com/monochange/monochange/pull/993)

`/projects`, the pages below it, and the public feedback portals at `/p/{organization}/{project}` are now HTML built with [`leptoskit_web`](https://docs.rs/leptoskit_web/0.5.1) in `monochange_app::site`. They were the last pages on Leptos. The app no longer depends on Leptos, `leptos_axum`, `leptos_meta`, `leptos_router`, or `server_fn`, and it ships no WASM. A feedback page used to load at least 560 KB of compressed modules before it could answer a click.

- **One build:** `leptoskit build --release --platform web --out <dir>`, run in `app/`, builds the server and the finished, precompressed site. `app/projects/leptoskit.toml` and the script that joined two sites into one are gone. `build:web` still writes to `app/target/site`.
- **Smaller image build:** the `Dockerfile` needs no `wasm32-unknown-unknown` target, Binaryen, or esbuild. The site has no `/pkg/projects` directory.
- **Site directory:** the image sets `LEPTOSKIT_SITE_ROOT`. The server still reads `LEPTOS_SITE_ROOT` and `LEPTOS_SITE_ADDR` when the new names are missing, so an environment written for an older image keeps working.
- **Forms have routes:** each form of these pages posts to a route beside its page, and the answer is a whole page or a `303` redirect. `editor.js` adds the formatting buttons, the preview, and the similar requests to the feedback form.
- **Reads for the clients stay:** the native apps and the extension still call the five addresses in `monochange_shared::api::READ_PATHS`, such as `/api/list_organizations` and `/api/project_overview`. The other generated `/api/…` addresses served only the website's own pages, and are gone.

**Migration for Rust code that uses the old pages:** `monochange_app::{app, components, frontend}`, `monochange_projects::{color_mode, components, error, pages}`, and the crates `monochange_projects_web` and `monochange_rpc_macros` are gone, with the `ssr` and `hydrate` features that chose between the server and the browser. Load the site before you build the router:

```rust
// Before
let router = build_router(&state, leptos_options, rate_limit);

// After
let assets = Arc::new(StaticAssets::load(&site_root));
let router = build_router(&state, rate_limit, assets);
```

- The functions in `monochange_projects::server_fns` take the state and the person who asks, and return `Refusal`. Call `portal_vote(&state, member, …)` where `portal_vote(…)` used to read both from the request.
- The bundle addresses in `monochange_shared::routing`, `is_projects_path`, and `cross_surface_target` are gone. Every link is an ordinary link now. The browser extension builds against the smaller crate and needs no change.

#### Render the public pages with leptoskit's web runtime

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #992](https://github.com/monochange/monochange/pull/992)

`/`, `/install`, `/pricing`, `/changelog`, `/book`, and `/login` are now HTML built with [`leptoskit_web`](https://docs.rs/leptoskit_web/0.5.1) in `monochange_app::site`, instead of Leptos components. Markup, styles, addresses, and the inline page script stay the same.

- **New shell:** `monochange_projects::site` holds the document head, header, footer, and error page. A page is a function that returns a `Page`, and its handler answers with `page.respond(&shell, &visit)`.
- **Whole responses:** a public page is sent as one finished document with a `content-length`. The changelog's version links arrive in place instead of being streamed after the rest.
- **Sign-in aliases:** spellings such as `/./login` answer `404` without starting a GitHub sign-in. They used to answer `404` and set the sign-in cookie anyway.

**Migration for Rust code that uses the old pages:** `monochange_app::pages::{home, book, install, pricing, changelog}` and `typed_routes::is_deferred_public_path` are gone. Mount `monochange_app::site::router`, or build one page from its function:

```rust
// Before
view! { <monochange_app::pages::home::HomePage /> }

// After
monochange_app::site::home::page(&visit.account).respond(&shell, &visit)
```

#### Serve the CLI, sign-in, and feedback operations with leptoskit's RPC server

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #991](https://github.com/monochange/monochange/pull/991)

`hosted_release_commit`, `hosted_release_request`, `hosted_workflow_dispatch`, `hosted_ci_decide`, `client_session_token`, `client_session_revoke`, `feedback_sdk_*`, `feedback_worker_*`, and `feedback_iframe_session` are now [leptoskit RPC actions](https://github.com/leptoskit/leptoskit/blob/main/docs/src/guide/sharing-the-rpc/queries-and-mutations.md) (`#[rpc::action]`) instead of Leptos server functions. Their addresses (`POST /api/<name>`), arguments, results, credentials, body limits, and JSON error bodies stay as they are, so released CLIs, SDKs, and apps keep working.

What callers can notice:

- **Rate limits:** a `429` from the per-address limit now carries the operation's own JSON error body, such as `{"status": 429, "code": "rate_limited", "message": "..."}` for the feedback clients. It was Leptos's plain `ServerError|...` text before.
- **Content type:** a body sent with a content type other than JSON is refused with `400`. An empty body counts as no arguments, so `client_session_revoke` accepts one.
- **Wrong method:** a `GET` to `hosted_ci_decide`, or an `OPTIONS` to any hosted operation, answers `405` instead of `401`.

`leptoskit.toml` sets `[rpc].path` to `/api`, so exported specs and generated clients name the addresses the server answers on.

**Migration for Rust code that calls these functions:** an operation now takes a request context and returns `leptoskit_rpc::Result`, so call it through a database handle that carries the application state and the caller.

```rust
// Before
let response = hosted_release_commit(request).await?;

// After
let db = state.db.with_context(caller.with(Arc::clone(&state)));
let response = rpc::call(&db, HostedReleaseCommit { request }).await?;
```

Match on `rpc::Error::Refused { status, code, message, .. }` where you matched `HostedRpcError`, `HostedCiDecideError`, `HandoffRpcError`, or `FeedbackRpcError`. `machine_gate`, `handoff_gate`, and `hosted_ci_decide_path` are gone; the RPC server checks callers itself.

#### Render the dashboard, account, connect, and sign-in pages with leptoskit's web runtime

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #993](https://github.com/monochange/monochange/pull/993)

`/dashboard`, `/account`, `/connect`, and `/auth/callback` are now HTML built with [`leptoskit_web`](https://docs.rs/leptoskit_web/0.5.1) in `monochange_app::site`, instead of Leptos components.

- **Forms have routes:** connecting a device, revoking one, signing out everywhere, and saving, testing, linking, or removing a model key each post to a route of their own. The answer is a whole page or a `303` redirect.
- **Page functions instead of `/api` endpoints:** the server functions that only these pages called are now plain functions that take the state and the user ID, and return `monochange_projects::server_fns::Refusal`. Their generated `/api/…` addresses are gone. Every RPC operation that the CLI, the extension, and the native apps call stays where it was.
- **One script:** `workspace.js` replaces only the parts of the page that a form changes, and filters the repository lists. The pages load no WASM.

**Migration for Rust code that uses the old pages:** `monochange_app::pages` is gone. Mount `monochange_app::site::router`. Pass the state and the user to the functions that used to read them from the request:

```rust
// Before
let devices = list_client_sessions().await?;
revoke_client_session(id).await?;

// After
let devices = list_client_sessions(&state, user_id).await?;
revoke_client_session(&state, user_id, &id).await?;
```

- `begin_sign_in` replaces `get_login_url`. `claim_sign_in` replaces `exchange_code`, and its `finish` exchanges the code.
- `installation_link` replaces `repository_connection`, and returns `None` when the GitHub App isn't set up.
- `connect_request` and `switch_connect_account` are gone. The routes of the connect page do their work.
- `UserModelKeysSection`, `RepositoryModelLinkControl`, `ModelKeysChanged`, and `focus_after_render` are gone, because their forms are part of the pages.
- `ConnectPreview`, `RepositoryConnectionStatus`, `Surface`, `surface_for_path`, and `is_public_ssr_path` are gone from `monochange_shared`. Every website page is plain HTML, so nothing has to tell them apart. The browser extension builds against the smaller crate and needs no change.

#### Name the release cohort when opening a release-cut setup pull request

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1031](https://github.com/monochange/monochange/pull/1031)

`open_release_cut_setup_pr` in `monochange_app::server_fns::installation` and `open_release_cut_setup_pull_request` in `monochange_app_api::release_cut_setup` take the release cohort to switch as a new last argument.

**Migration:** pass `None` for a repository without release cohorts. The result is the same as before.

```rust
// Before
open_release_cut_setup_pr(&state, user_id, "acme/web").await?;

// After
open_release_cut_setup_pr(&state, user_id, "acme/web", None).await?;
open_release_cut_setup_pr(&state, user_id, "acme/tracks", Some("backend")).await?;
```

For a repository with `[cohort.*]` tables:

- `None` and unknown cohorts are refused before anything is written, and the error lists the cohorts. An id that breaks the cohort id rules is refused before any request to GitHub.
- A named cohort sets `strategy = "cut"` in `[cohort.<id>.pull_requests]`, and no other cohort changes its strategy.
- `default` sets it in `[source.pull_requests]`, and pins every cohort that inherited the strategy to `strategy = "rolling"`.
- The setup branch is `monochange/enable-release-cuts-<cohort>`, and no workflow file is committed.

### 🚀 Feature

- **Deploy the shared server to leptoskit Cloud.** The website release job now deploys to leptoskit Cloud. Before the first rollout, follow the [cutover guide](https://github.com/monochange/monochange/blob/main/app/deploy/CLOUD.md) to provision the deployment token, transfer the existing signing and encryption keys, and restore a verified SQLite snapshot. The image runs as UID 1000 and requires an encrypted off-volume backup before starting. Install the updated Compose service definition before using the DigitalOcean fallback. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #974](https://github.com/monochange/monochange/pull/974)

#### Try the website on leptoskit Cloud before a release

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #996](https://github.com/monochange/monochange/pull/996)

`leptoskit cloud deploy -e staging` deploys the working tree to a new `staging` environment. It starts with an empty database, signs people in at its own address and keeps no backups. Production still refuses to start without its data and an off-volume backup repository.

The [Cloud runbook](https://github.com/monochange/monochange/blob/main/app/deploy/CLOUD.md) now lists the exact commands for creating the project, preparing production and moving the data and the domain. Two things in the image changed for Cloud:

- The site is at `/app/dist` instead of `/app/site`, where Cloud looks for the files it serves from its edge. Update anything that copies files out of the image, or that sets `LEPTOSKIT_SITE_ROOT` to the old path.
- The server answers `www.` and `app.` in front of its own host with a permanent redirect, because Cloud has no proxy that does.

Building the image no longer compiles the leptoskit CLI. It downloads the binary of the pinned release and checks its digest, so a leptoskit bump also has to replace the two digests in the `Dockerfile`.

- **Connect assistants to the Cloud API.** The leptoskit Axum server exposes the scoped MCP endpoint at `/mcp` with OAuth discovery, S256 authorization codes and revocable bearer tokens. Set `MONOCHANGE_MCP_REDIRECT_URIS` to the exact HTTPS callbacks of approved public clients. Run `app/deploy/mcp-plugins.sh` to generate client bundles from the server inventory. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #974](https://github.com/monochange/monochange/pull/974)

### 🐛 Fixed

#### Ship the feedback of a cohort release from its pull request list

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1034](https://github.com/monochange/monochange/pull/1034)

The `release.published` webhook now reads the hidden cohort comment in the release body:

| Release body           | Feedback marked as shipped                                                                   |
| ---------------------- | -------------------------------------------------------------------------------------------- |
| No comment             | All merged feedback of the repository, as before                                             |
| Valid comment          | Merged feedback whose pull request is listed and belongs to the repository in the webhook    |
| Damaged or two of them | None. The app logs the warning `release ships no feedback` with the reason and repository id |

Prereleases still ship nothing. The body is read from the webhook, so there is no migration, no new permission, and no new GitHub request.

In `monochange_app_api`, `Delivery::ReleasePublished` gains `pull_requests: Option<BTreeSet<u64>>`; `None` keeps the previous behavior. `monochange_app_feedback` adds `FeedbackService::ship_merged_pull_requests`.

- **Document the classification 0.5 schema.** The change classification reference now shows how to inspect `breaking_changes` and follow each finding ID to its evidence. Use `classification.v0.5.schema.json` for new reports and retain `classification.v0.4.schema.json` for archived reports. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #978](https://github.com/monochange/monochange/pull/978)
- **Keep earlier CLI breaks in the release floor.** Previously, `monochange change classify --format json` could blame a follow-up pull request for an option removed on the base branch. The same command now keeps the removal in `decision.release_floor` and flags uncertain attribution with `decision.review_required`. When the release commit is the base and the checkout matches the candidate, the removal also raises `decision.enforceable_minimum` to `major`, even if the library API stayed compatible. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #978](https://github.com/monochange/monochange/pull/978)
- **Keep native and extension lockfiles in sync with app releases.** Release preparation now updates both clients’ local Cargo packages when the app version changes. It verifies locked resolution before creating the release commit so Android and iOS builds can keep using `cargo test --workspace --lib --locked`. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #979](https://github.com/monochange/monochange/pull/979)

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

#### Describe `/refresh` correctly in the status banner of frozen releases

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1040](https://github.com/monochange/monochange/pull/1040)

The banner of a frozen release pull request promised that `/refresh` cuts from the latest green commit, even with `source_commit = "head"`, which cuts from the newest commit whether its checks passed or not. The banner now names only the branch:

```text
before: comment `/refresh` to re-cut from the latest green commit on `main`.
after:  comment `/refresh` to re-cut from `main`.
```

What `/refresh` does has not changed. Open pull requests show the new text the next time a release run updates their banner. The [frozen release cuts guide](https://monochange.dev/book/guide/16-frozen-release-cuts) shows it too.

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

- **Explain that release pull request settings are repository-wide.** The configuration guide and first-release setup walkthrough now state that `[source.pull_requests]` applies to the whole repository rather than an independent pull request per package or group. They also note that placing `pull_requests` under `[package.<id>]` or `[group.<id>]` fails validation. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #983](https://github.com/monochange/monochange/pull/983)

#### Correct the GitHub Actions workflow in the frozen release cuts guide

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1033](https://github.com/monochange/monochange/pull/1033)

The workflow in the guide could not open a cut, because it opened the release pull request without preparing a release first. If you copied it, replace it with the [new version](https://monochange.dev/book/guide/16-frozen-release-cuts), which calls one command that prepares, commits, and opens the release:

```toml
[source.pull_requests.cut]
source_commit = "head"

[cli.release-pr]
inputs = [
	{ name = "refresh", type = "boolean", default = false },
	{ name = "from", type = "string" },
]
steps = [
	{ type = "PrepareRelease", inputs = ["refresh", "from"] },
	{ type = "CommitRelease", inputs = ["refresh"] },
	{ type = "OpenReleaseRequest", inputs = ["refresh"] },
]
```

Set `source_commit = "head"` when the job runs on every push. The running job is a pending check on the pushed commit, so `"latest_green"` skips that commit and misses its changeset.

The guide also explains which jobs need a shared concurrency group. With GitHub's default settings, a waiting publish job is cancelled when a third job joins its group, even with `cancel-in-progress: false`. Add `queue: max` to keep it:

```yaml
concurrency:
  group: release
  queue: max
```

A new section describes the sync pull request, which covers the published cuts of every release cohort and lists their tags in its title.

#### Keep hosted cut refreshes within one release cohort

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1029](https://github.com/monochange/monochange/pull/1029)

A hosted `/refresh` could comment on and close another cohort's release PR, because the app compared only the part of the head branch before `/release/`. It now closes the older PR only when both PRs belong to the same series:

- **Head branch:** everything before the cut id must match. A refresh of `monochange/release/backend/v1.5.0` can replace `monochange/release/backend/v1.4.0`, but not `monochange/release/sdk/v1.4.0` or `monochange/release/v1.4.0`.
- **Base branch:** both must be frozen cut branches with the same root, such as `release/`. Later segments can change, so templates like `release/{{ major }}.x/{{ cut_id }}` keep working.
- **Cut metadata:** if both PR bodies have readable metadata, it must name the same cohort. PRs without metadata and release notes that quote a monochange marker still refresh.

The app now checks the older PR before it creates or updates the replacement, so a rejected refresh no longer leaves two open cut PRs. The branches pushed by the earlier release commit step stay in place. An older PR that is already closed or merged no longer gets a "Superseded" comment.

#### Fix the release workflow in release-cut setup pull requests

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1035](https://github.com/monochange/monochange/pull/1035)

The setup pull request adds a `.github/workflows/release-cut.yml` that works with the `release-pr` and `post-merge-release` variants of `monochange/actions`. `examples/frozen-release-cuts` now contains the same workflow.

If you merged an earlier setup pull request, replace the workflow with the [current one](https://github.com/monochange/monochange/blob/main/examples/frozen-release-cuts/.github/workflows/release-cut.yml), or make these changes:

- **Token:** pass `github-token`. The old workflow passed `token`, which the action ignores, so pull requests were opened with the default token even if you set the `MONOCHANGE_GITHUB_TOKEN` secret.

  ```yaml
  # Before
  token: ${{ secrets.MONOCHANGE_GITHUB_TOKEN || secrets.GITHUB_TOKEN }}

  # After
  github-token: ${{ secrets.MONOCHANGE_GITHUB_TOKEN || github.token }}
  ```

- **Concurrency:** give the `cut` and `publish` jobs the same group. Without it, a new cut can overwrite a merged one before it is tagged.

  ```yaml
  concurrency:
    group: release
    queue: max
  ```

- **Branches:** run on `release/**`. `release/*` misses branches with another slash in their name. The setup also quotes your default branch, so names like `1.0` work.

Also check two settings in `monochange.toml`. The setup now writes these values unless you have set the keys already, and the pull request warns you about values that cause trouble:

```toml
[source.pull_requests.cut]
source_commit = "head"

[source.pull_requests.sync]
auto_merge = false
```

- **`source_commit`:** the release job is itself a pending check on the pushed commit, so `"latest_green"` skips that commit and its changeset. If older commits don't use cuts yet or have no checks, the job fails on every push.
- **`auto_merge`:** with `true`, the publish job fails after the release is out if the repository doesn't allow auto-merge.

For a release cohort, the setup writes `source_commit` in `[cohort.<id>.pull_requests.cut]`. Cohorts that used cuts before keep their settings.

The workflow needs a `monochange/actions` release that includes [the fix for `release-pr`](https://github.com/monochange/actions/pull/188). Older versions, including v0.12.7, fail because they don't prepare the release first.

It creates the tags and the GitHub release. To publish to package registries too, set `publish-packages: true` on the `post-merge-release` step.

- **Update monosecret to 0.5.5 with patched pgp 0.22.1.** The app workspace now resolves the published `monosecret`, `monosecret_derive`, and `monosecret_rpc` 0.5.5 crates from crates.io. `monosecret` 0.5.5 upgrades its OpenPGP dependency from `pgp` 0.20.0 to `pgp` 0.22.1, which includes the fix for CVE-2026-152081 (GHSA-4vxg-2w9c-g4c9) and requires `serde_json` 1.0.157, already locked in `app/Cargo.lock`. No `monochange_app_api` API changes are required: `declare_secrets!`, `Config::try_from`, `Resolved<T>`, and the generated builder keep their existing signatures and behavior. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #977](https://github.com/monochange/monochange/pull/977)
- **Document what publish dry runs do for Python and Go.** The ecosystem guide now says that dry runs and readiness checks only run `uv build` for Python packages, and only look the tag up with `git tag --list` for Go modules. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1045](https://github.com/monochange/monochange/pull/1045)
- **Document `--from` for `PublishPackages`.** The `PublishPackages` step reference, CLI step guide, and generated configuration schema now describe the optional `from` git ref, its `HEAD` default, and that it selects the release record without checking out source. They also document that a real publish with an explicit `from` requires the current checkout to match the selected revision and fails closed before registry contact otherwise. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #985](https://github.com/monochange/monochange/pull/985)

#### Publish v0.13 schema assets and reference entries

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #984](https://github.com/monochange/monochange/pull/984)

Publishes the frozen `v0.13` JSON Schema assets under `docs/src/schemas/` (`monochange.v0.13.schema.json`, `overrides.v0.13.schema.json`, and `release-record.v0.13.schema.json`), updates the moving `release-record.schema.json` alias to include the optional `cohort` and `handoff_changesets` release-record properties, and lists the new `v0.13` URLs in `docs/src/reference/schemas.md`.

All previously published `v0.12` schema assets (`monochange.v0.12.schema.json`, `overrides.v0.12.schema.json`, and `release-record.v0.12.schema.json`) remain published and unmodified so existing non-cohort workspaces and `v0.12` readers continue validating against their pinned schema URLs.

- **Explain publish plans without a ready package.** The publish rate-limit guide and the `PlanPublishRateLimits` reference now say when a plan with a readiness artifact fails and when it is empty. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1002](https://github.com/monochange/monochange/pull/1002)
- **Document how CI can select the release cohorts that changed.** The configuration guide now shows how to build a CI job matrix with `monochange cohorts affected --since <ref>`. It has a script to copy that also handles a branch's first push and scheduled runs, and lists which changes affect which cohorts and what to pass after a force push or on a pull request branch. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1004](https://github.com/monochange/monochange/pull/1004)
- **Explain when to release every cohort instead of the affected ones.** The configuration guide now says that `monochange cohorts affected` does not analyze source code. If you rely on source analysis instead of changesets to raise bumps, build the CI matrix from `monochange cohorts list`. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1005](https://github.com/monochange/monochange/pull/1005)
- **Document opt-in `[cohort.*]` configuration and `monochange cohorts list`.** Updates the configuration guide (`docs/src/guide/04-configuration.md`), first-release setup note (`docs/src/guide/02-setup.md`), and published configuration JSON schema (`docs/src/schemas/monochange.schema.json`) to document opt-in `[cohort.<id>]` configuration, consuming-cohort `cross_cohort_bumps` policies (`"handoff"`, `"ignore"`, `"error"`), minimal `[cohort.<id>.pull_requests]` inheritance and cut `branch_template` overrides, and `monochange cohorts list`. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #986](https://github.com/monochange/monochange/pull/986)
- **Document how releases update dependent cohorts.** The configuration guide now explains what each `cross_cohort_bumps` policy does, shows a generated handoff changeset, and lists which dependency constraints a release updates. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #997](https://github.com/monochange/monochange/pull/997)
- **Document how to publish cohorts in the right order.** The configuration guide now shows how a release pull request lists upstream cohorts with unreleased changes. The `PublishReadiness` reference explains how to warn about or block packages whose dependencies in other cohorts are not published yet. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1001](https://github.com/monochange/monochange/pull/1001)

#### Guide to separate release pull requests with release cohorts

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1033](https://github.com/monochange/monochange/pull/1033)

The new [release cohorts guide](https://monochange.dev/book/guide/18-release-cohorts) shows how to go from one release pull request to one for each part of a repository, such as a backend, a frontend, and SDKs. It starts with the smallest setup, follows one release from changeset to published, and covers dependencies between cohorts, frozen cuts, the `Latest` badge, the GitHub Actions workflow, existing repositories, and common errors.

The configuration reference now lists every `[cohort.<id>]` and `[cohort.<id>.pull_requests]` key with its default and what it inherits. The new [`release-cohorts` example](https://github.com/monochange/monochange/tree/main/examples/release-cohorts) has a complete workspace and workflow to copy.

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

- **Document cohort-scoped rolling release planning and preview cache semantics.** Updates the workspace guides (`docs/src/guide/02-setup.md`, `docs/src/guide/04-configuration.md`, `docs/src/readme.md`) to document rolling cohort planning with `--cohort <id>` and `--cohort all --dry-run`, explicit `default` selection even when all owners are assigned, Invariant 5 single-cohort changesets with `monochange create` auto-splitting, and the distinction between untouched durable workspace files versus gitignored `.monochange/local/` preview caches. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #988](https://github.com/monochange/monochange/pull/988)
- **Document per-cohort prerelease state and how to move existing state.** The configuration guide now lists where each release cohort commits its prerelease state and gives the steps for splitting `.monochange/prerelease-state.json` when a repository adds, renames, or removes a cohort during an open prerelease series. The setup and `PrepareRelease` pages name `.monochange/prerelease-state/<cohort>.json` among the files to keep in git. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1000](https://github.com/monochange/monochange/pull/1000)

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

- **Document release pull requests for each release cohort.** The configuration guide now covers how each rolling cohort's release pull request is named, labelled, and marked, when an empty cohort's pull request is closed, which token closes it, and how the `Latest` badge and `cohort` output follow the released cohort. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #995](https://github.com/monochange/monochange/pull/995)
- **Document how cohort releases mark feedback as shipped.** The configuration guide explains the hidden comment that names the pull requests of each cohort's GitHub release, and what happens to feedback when it is removed or damaged. The guide on building feedback with an agent says that a repository with cohorts needs a changeset in each fix. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1034](https://github.com/monochange/monochange/pull/1034)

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

- **Explain when a dependent cohort can release after a frozen cut.** The [release cohorts guide](https://monochange.dev/book/guide/18-release-cohorts) and the [frozen cuts guide](https://monochange.dev/book/guide/16-frozen-release-cuts) now say that a handoff changeset and the new version reach the base branch together, with the sync pull request. They show how `monochange cohorts list` names the handoffs that wait, and which of your own dependency constraints the sync keeps. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1037](https://github.com/monochange/monochange/pull/1037)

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

#### Serve bundle assets from immutable versioned URLs

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #989](https://github.com/monochange/monochange/pull/989)

Documents now reference the stylesheet, JavaScript and WASM as `/assets/<version>/pkg/…`, where the version is a hash of every built `/pkg` file. The current version is served with `Cache-Control: public, max-age=31536000, immutable`. Plain `/pkg/…` paths and URLs from another release still answer with `max-age=0, must-revalidate`, so existing links keep working and no proxy change is needed.

- **Stylesheet order.** The shell links the stylesheet ahead of the WASM preload, and the preload carries `fetchpriority="low"`.
- **Page cache.** `SsrCache` skips only requests that carry `__Host-monochange_session` or `Authorization`. Other cookies, such as the pending sign-in cookie that `/login` sets, no longer bypass it.
- **Book images.** Rendered chapters mark images `loading="lazy"`.

- **Document a CI gate for the whole release.** The publish rate-limit guide now has a short Bash gate that stops a CI job unless every package in the recorded release is ready. It explains why the job must check the top-level `status` and why it needs no second package list. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #1003](https://github.com/monochange/monochange/pull/1003)

<details>
<summary><strong>🔨 Refactor</strong></summary>

#### Run the website database on leptoskit

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #987](https://github.com/monochange/monochange/pull/987)

The server opens, migrates, and queries its SQLite file through [leptoskit's database layer](https://github.com/leptoskit/leptoskit/blob/main/docs/src/guide/22-database.md) instead of SQLx. Tables and data stay as they are, and the deployment needs no new settings.

- **First start:** the server copies the migration history from `_welds_migrations` to `_leptoskit_migrations`, then applies only what is new. `_welds_migrations` stays, so the image that ran before this release still starts after a rollback.
- **Later rollbacks:** an image that finds a migration from a newer release logs a warning and starts, instead of stopping.
- **`DATABASE_URL`:** use a plain path, such as `sqlite:///data/app.db`. A URL with options after `?` now stops startup, because the server sets the connection options itself.
- **New migrations:** add a directory with `migration.sql` and `down.sql` under `app/crates/monochange_app_db/migrations`, and name it at the end of `registry.txt`. An applied migration can no longer change; startup stops when its SQL differs.
- **Logs:** database errors keep the driver's message in the logs, while responses no longer repeat it.

</details>

## 0.7.0

### 💥 Breaking Change

#### Reduce web app binary size, CSS output, and runtime overhead

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #966](https://github.com/monochange/monochange/pull/966)

- Precompile static book assets (`.svg`, `.png`, `.json`) with build-time SHA-256 ETags in `build.rs` and remove runtime `include_dir`, `syntect`, and duplicate markdown rendering from `monochange_app::book`.
- Replace `welds`, `welds-connections`, `typed-builder`, and unused ORM models in `monochange_app_db` with a lightweight `sqlx` migration runner over `_welds_migrations`, and add missing SQLite indexes on `repository_model_links(installation_id)`, `release_jobs(schedule_id)`, and `release_schedules(repository_id)`.
- Remove unused workspace dependencies (`monochange_github`, `monochange_hosting`, `minijinja`, `argon2`), dead files (`wbindgen-externref-xform.js`, `index.html`, unused `AppError` / `ai_analyze_issue`), the stray `@source` directive in `style/input.css`, and 12 unreferenced CSS rules.
- Cache parsed `DecodingKey` values in `OidcVerifier`'s JWKS cache, avoid deep-cloning `FeedbackState` in `console_view`, fix oversized-body handling in `SsrCache`, stop refetching `get_session()` on every pathname navigation in `NavBar`, and extract `MONOCHANGE_WEBSITE_VERSION` at compile time.

The release bundle can be built and measured with:

```text
cargo build --profile dist -p monochange_app
```

#### Serve public website routes as zero-WASM SSR and shrink web bundles and server binary

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #972](https://github.com/monochange/monochange/pull/972)

- Add `monochange_shared::routing::is_public_ssr_path` and route cross-boundary links via `cross_surface_target` so public pages (`/`, `/install`, `/pricing`, `/changelog`, `/book`, `/book/*`, `/login`) render pure SSR with a lightweight progressive script (`public-chrome.js`, 100% V8 test coverage) instead of preloading or hydrating WebAssembly.
- Gate `monochange_app::pages::{book, changelog, home, install, pricing}` and `monochange_app::server_fns::{book, releases}` with `#[cfg(not(target_arch = "wasm32"))]` so they are excluded from the browser WASM bundle, reducing `site/` WASM by 636 KB raw (-25.9%) / 264 KB gzip (-26.5%) and the eager website entry (`monochange_app_bg.wasm`) by 78.4 KB raw (-9.4%) / 20.9 KB gzip (-6.4%). Callers targeting `wasm32` should only reference the interactive website modules (`account`, `connect`, `dashboard`).
- Collapse 9 duplicate `<ActionForm>` monomorphizations in `monochange_projects_web`'s feedback console into a shared `ConsoleActionForm` helper (-5.3 KB raw on `split___feedback_console_route_view`).
- Deflate precompiled book sections and static book assets in `monochange_app/build.rs` and inflate lazily on demand via `OnceLock`, shrinking the stripped `monochange_app` server binary by 3.20 MiB (-5.0%) and collapsing generated `compiled_book.rs` from 2.8 MB to 252 bytes.
- Configure size-oriented release profiles (`opt-level = "z"`, strip, `panic = "abort"`) in `app/native/Cargo.toml`, `extension/Cargo.toml`, and `extension/leptoskit.toml` (`optimize = "size"`).
- Refresh `scripts/website-size-baseline.json`, tighten `scripts/website-budgets.json` and `app/leptoskit.toml` (`budget_kib = 270`), and wire `node scripts/website-size.ts check` plus chrome/size Vitest suites into `.github/workflows/app-ci.yml`.

Code importing public page modules from `monochange_app` should gate them to non-`wasm32` targets:

```rust
#[cfg(not(target_arch = "wasm32"))]
use monochange_app::pages::book;
#[cfg(not(target_arch = "wasm32"))]
use monochange_app::pages::changelog;
#[cfg(not(target_arch = "wasm32"))]
use monochange_app::pages::home;
#[cfg(not(target_arch = "wasm32"))]
use monochange_app::pages::install;
#[cfg(not(target_arch = "wasm32"))]
use monochange_app::pages::pricing;
```

#### Eliminate web server N+1 queries, redundant GitHub calls, and read-only state writes

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #971](https://github.com/monochange/monochange/pull/971)

- Embed precomputed `FeedbackStageCounts` on `ProjectSummary` via batched `SQLite` `json_each` aggregation (`monochange_app_db::feedback::load_feedback_stage_counts`) and `find_organizations_by_ids` / `list_projects_for_organizations`, removing per-card and project-page `feedback_console` RPC fan-outs. `ProjectFeedbackSummary` now takes precomputed `counts: FeedbackStageCounts` directly instead of fetching `feedback_console` per card.
- Cache GitHub App installation tokens (bounded, respecting `expires_at` with a 5-minute safety buffer) and `/app` requested permissions in `GitHubAppAuth`, sharing `/app` metadata with `installation_url`.
- Coalesce concurrent in-flight `organization_owner` GitHub membership checks via `AppState::org_owner_coalescer` with zero cross-request staleness.
- Wire batched `detect_repositories_release_cut_suggestions` into the `release_cut_suggestions` server function.
- Replace O(M^2) scans and repeated tokenization in `console_view` with single-pass `FeedbackService::similar_for_all_items` and indexed lookups, and debounce `ShareForm` draft similarity queries by 300 ms on `wasm32`.
- Stop read-only embedded feedback endpoints (`POST /suggestions`, `GET /conversations/{id}`, `GET /items/{id}`) from rewriting `project_feedback.state_json` by tracking read quota deltas in `EmbeddedReadQuotaTracker` alongside persisted quotas, use `BEGIN IMMEDIATE` in `save_feedback`, and precompute lowercased book titles in `BookIndex`.

Callers constructing `ProjectSummary` literals should populate `feedback_counts` (or set `None`):

```rust
let summary = ProjectSummary {
	slug: "api".to_owned(),
	name: "API".to_owned(),
	description: String::new(),
	repository_count: 1,
	feedback_counts: None,
};
```

### 🐛 Fixed

#### Adopt the published leptoskit 0.4.0 and MonoSecret 0.5.4 releases

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #960](https://github.com/monochange/monochange/pull/960)

The web app, native workspace, browser extension, and the managed `leptoskit` CLI now build against the published `0.4.0` release (upstream tag `v0.4.0`, commit `53bc831f18612affb2723f5b810f136eda4e94e8`) from crates.io instead of the immutably pinned Git revision `fa3d29f8e8c837b19f92f1e9a95f699803543767`. Every direct dependency in the three workspaces and the root CLI pin name the same version, and all three lockfiles resolve it from the registry.

Before:

```toml
# Cargo.toml [workspace.metadata.bin]
leptoskit_cli = { version = "0.3.0", git = "https://github.com/leptoskit/leptoskit", rev = "fa3d29f8e8c837b19f92f1e9a95f699803543767", locked = true, bins = ["leptoskit"] }
```

After:

```toml
# Cargo.toml [workspace.metadata.bin]
leptoskit_cli = { version = "0.4.0", locked = true, bins = ["leptoskit"] }
```

`scripts/leptoskit-cli.sh` now proves registry provenance instead of a Git revision: every `leptoskit*` package in `app/Cargo.lock`, `app/native/Cargo.lock`, and `extension/Cargo.lock` must resolve from crates.io at the pinned version, and a cached `.bin` install is reused only when cargo's install manifest names `leptoskit_cli <version> (registry+https://github.com/rust-lang/crates.io-index)` and owns the `leptoskit` binary. The Docker image installs and verifies the same pinned release. `wasm-bindgen` stays at `=0.2.129`, the version embedded in the new CLI's `wasm-bindgen-cli-support`.

The app's own MonoSecret dependency moves from `0.3.5` to the published `0.5.4` release, so one MonoSecret version serves both the app and leptoskit's dependency instead of resolving two copies. `declare_secrets!`, `Config::try_from`, and `Resolved<T>` keep their existing shapes; the secret-loading tests exercise the manifest and provider routing against the new release.

#### Adopt the published leptoskit 0.5.0 release

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #963](https://github.com/monochange/monochange/pull/963)

The web app, native workspace, browser extension, and managed `leptoskit` CLI now build against the published `0.5.0` release from crates.io. The web app keeps its Leptos 0.9 view tree; a small adapter (`monochange_rpc_macros`) publishes each existing Leptos `#[server]` function to `leptoskit_rpc` 0.5's OpenAPI registry, because 0.5 replaced the re-exported Leptos `ServerFn` trait with its own. The adapter records the same `/api/<endpoint>` path, successful output type, JSON error encoder, and default `POST`/JSON protocol, so the existing `#[api]` metadata and generated clients are unchanged.

The native and extension screens moved from the removed `view!` markup to the typed builder API. The file-route map was regenerated with the 0.5 router plugin and still calls each route's `page()`. The web app no longer depends on the unused `leptoskit` facade, and the extension no longer depends on external Leptos. The managed CLI pin in `[workspace.metadata.bin]` is `0.5.0`; `scripts/leptoskit-cli.sh` installs and verifies that release from crates.io.

#### Adopt the published leptoskit 0.5.1 patch

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #968](https://github.com/monochange/monochange/pull/968)

The web app, native guest, browser extension, and managed `leptoskit` CLI now build against the published `0.5.1` release from crates.io. Every direct dependency in the three workspaces and the root `[workspace.metadata.bin]` `leptoskit_cli` pin name `0.5.1`, and all three lockfiles resolve it from the registry.

The `monochange_rpc_macros` adapter keeps publishing the existing Leptos `#[server]` functions to `leptoskit_rpc` 0.5.1's `ServerFn` trait; the file-route map and the native/extension builder screens are unchanged. This is a patch for `monochange_app` and `monochange_extension`.

#### Refresh the native and extension locks to MonoSecret 0.5.4

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #962](https://github.com/monochange/monochange/pull/962)

`app/native/Cargo.lock` and `extension/Cargo.lock` still resolved MonoSecret 0.5.0 after the leptoskit 0.4.0 upgrade, while `app/Cargo.lock` already resolved 0.5.4 from the app's direct dependency. Both nested workspaces reach MonoSecret only through leptoskit 0.4.0, which requires `0.5.0` with the `client` feature and default features off. The caret requirement allows 0.5.4, and 0.5.4 provides the same `client` feature (`dep:secrecy`), so the lock refresh changes only the version and checksum. No new packages are pulled in.

Verified with `cargo metadata --locked` in app, native, and extension, and `cargo check --locked` for the native host, the native `web` feature on wasm32, and the extension `extension` feature on wasm32.

#### Reduce CLI binary size by 33.8% and accelerate discovery, linting, and analysis

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #965](https://github.com/monochange/monochange/pull/965)

Optimize the `monochange` CLI binary size and runtime performance across discovery, linting, release preparation, and semantic change analysis, while removing dead internal code:

- **Binary size (-33.8%: 24.36 MiB → 16.13 MiB)**: replace `octocrab` with direct `reqwest` GitHub REST calls, drop unused `octocrab` and `miette` dependencies, trim Cargo features across workspace crates, de-monomorphize `versioned_files.rs`, and configure `[profile.dist]` with `opt-level = "s"`.
- **Workspace discovery & linting (2.1×–3.2× faster)**: add `PackageRecord::new_normalized` and `DiscoveryPathFilter::from_normalized_root`, share cached root-ignore metadata and direct bounded glob walks via `workspace_glob_paths_many_with_filter`, parallelize manifest parsing and lint suites while avoiding inner Rayon contention, and cache compiled lint globs and `minijinja` environments.
- **Changeset loading, analysis & release preparation (2.9× faster `analyze`)**: add a zero-allocation scalar frontmatter fast path in `monochange_config`, share one `ChangesetLoadContext` during validation, fast-path `monochange_analysis` to the working tree when discovery files are unchanged, read `.git/HEAD` directly for `git_current_branch`, use cached `git_binary()` paths, overlap cache validation checks in `prepared_release_cache`, and fix `step display-versions --dry-run --format json`.
- **Dead code cleanup**: remove unused internal helpers (`LintRuleConfigExt`, `read_git_commit_message`, duplicate `render_unified_file_diff`, 7 duplicate non-context config helpers, and unused `templates/release-cut.yml`) and stale `#[allow(dead_code)]` attributes.

The release binary and the faster commands can be checked with:

```text
monochange --version
monochange analyze --format json
```

#### Optimize JS/TS and Flutter packages and build scripts

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #964](https://github.com/monochange/monochange/pull/964)

Reduce runtime overhead and published package/bundle sizes across the JavaScript, TypeScript, and Flutter packages and workspace build tooling:

- `@monochange/cli`: streamline CLI launcher execution and enable minification in `tsdown.config.json`.
- `@monochange/feedback`, `@monochange/feedback-react-native`, `@monochange/feedback-worker`, `monochange_feedback`, and `monochange_app` embedded `feedback.js`: trim package exports/files, optimize widget/worker runtime paths, and reuse HTTP clients in the Flutter feedback client.
- Workspace build scripts (`scripts/build-feedback.ts`, `scripts/check-rust-cfg-test.ts`, `scripts/leptoskit-plugin/optimize-web-wasm.ts`, `scripts/leptoskit-plugin/web-assets-plugin.ts`, `scripts/website-size.ts`): skip redundant gzip-9/brotli-11 compression work when fast default gzip shows no improvement, and reduce filesystem/stat overhead.

## 0.6.1

### 🚀 Feature

#### Add one-step repository keys, project feedback summaries, and page descriptions

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #956](https://github.com/monochange/monochange/pull/956)

Server functions and components behind the monochange.dev design refresh:

- New `create_and_link_user_model_key(repository_id, label, provider, base_url, model, api_key)` server function (`POST /api/create_and_link_user_model_key`, tag `model_keys`). It creates a personal AI model key and links it to one personal repository. When the key can't be saved, nothing is linked.
- `ModelKeysChanged` gains `linked: RwSignal<Option<i32>>`, the repository whose row last added a key. `ModelKeyFormFields` takes an optional `submit_subject` that is spoken after the submit label. `focus_after_render(id)` focuses an element once the next frame renders it.
- `ProjectCard` takes an optional `organization`. With it, the card renders `ProjectFeedbackSummary`, which loads `feedback_console` and summarizes stages through the new `feedback_summary(stages) -> Vec<String>`.
- `PortalSnapshot` gains `maintains: bool`, so a maintainer viewing their own portal sees counts instead of vote buttons.
- `ConsoleContent` takes the project's feedback settings as optional children instead of rendering `EmbeddedFeedbackPanel` itself.
- Triage titles no longer prefix bug reports with `Problem on <route>:`; the title is the reporter's first sentence, and the page stays in `PageContext`.
- The portal tracker counts `Stage::Discussing` as step 2 (**Under review**).
- The document shell emits `description` and `og:description` from `page_description(path)`. Docs chapters derive theirs from the chapter introduction, and portals from the project description.
- `app/DESIGN.md` and `app/PRODUCT.md` describe the new tracker labels, the supported ecosystems, and the sign-in states. `docs/agents/changeset-quality.md` adds voice rules for user-facing notes.

### 🐛 Fixed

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

- **Document per-package prerelease overrides and `.monochange/overrides.toml`.** Updates the starter `monochange.toml` template generated by `monochange init` with commented per-package and per-group `prerelease` override examples, and documents per-package/per-group prerelease mode, `start_number`, `.monochange/overrides.toml` (`overrides.schema.json`), group detachment and rejoining, never-released packages, mixed dependency isolation, and npm dist-tags across the configuration, setup, and assistant guides. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #951](https://github.com/monochange/monochange/pull/951)

#### Derive `Clone` on `LazyRoute` types for `leptos_router` 0.9.0-rc2

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #953](https://github.com/monochange/monochange/pull/953)

`leptos_router 0.9.0-rc2` added a `Clone` supertrait bound to `leptos_router::LazyRoute`.

- Derives `Clone` on all 15 `LazyRoute` route structs across `monochange_projects_web` and `monochange_app`.
- Updates `app/Cargo.lock` to the `leptos 0.9.0-rc2` crate family so CI and release PR builds validate cleanly against the latest compatible crates.io release.

#### Build the website image with Node.js 24.24.0

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #957](https://github.com/monochange/monochange/pull/957)

The website image builder downloads Node.js to run the leptoskit tooling plugin. Node.js 24.22.2 is in the range covered by the December 9, 2026 security releases, including the high-severity HTTP/2 and TLS fixes. The builder now fetches 24.24.0 and checks the archive against the official SHASUMS256 digest before extracting it. The published runtime image still ships only the Rust server.

Rebuild the image so the site tooling plugin runs on the patched Node.js release.

#### Load .monochange/overrides.toml and per-target prerelease configuration

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #948](https://github.com/monochange/monochange/pull/948)

Adds support for optional branch-level configuration overlays in `.monochange/overrides.toml` as well as inline `prerelease` overrides on `[package.<id>]` and `[group.<id>]` in `monochange.toml`, and exposes `monochange_config::workspace_overrides_schema()` so editors and CI can validate `.monochange/overrides.toml` against the published schema.

Teams can enable prerelease mode for individual packages or groups on a branch without editing `monochange.toml`:

```toml
#:schema https://monochange.github.io/monochange/schemas/overrides.schema.json

[prerelease]
start_number = 1

[package.experimental.prerelease]
channel = "rc"
```

Unknown package or group ids, invalid SemVer prerelease channels, empty branch patterns, and `base = "fixed"` without `base_version` are rejected during configuration loading and validation.

#### Render GFM alerts in monochange_app book and preserve html classes on theme toggle

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #958](https://github.com/monochange/monochange/pull/958)

Updates `monochange_app`, `monochange_projects`, and the standalone mdBook theme to support richer book rendering while staying within asset budgets:

- **Book markdown pipeline (`build.rs` and `src/book.rs`)**: Enables `pulldown_cmark::Options::ENABLE_GFM`, transforms GFM alert blockquotes into `.book-callout` `<aside>` elements, converts task-list markers to styled spans, expands syntax language aliases (`ts`, `tsx`, `typescript`, `mjs`, `cjs`, `nu`, `dotenv`, `env`, `yml`), and expands `ammonia` sanitization allowlists for `<aside>`, `<kbd>`, and `aria-hidden`.
- **Book UI and stylesheets (`src/pages/book.rs`, `style/input.css`, `docs/theme/`)**: Adds per-chapter `<Meta name="description">`, collapsible `NavBranch` navigation, mobile TOC, chapter-grouped search results, and removes duplicate Tailwind `@source` and dead CSS rules while fixing `.book-mobilebar` viewport overflow.
- **Theme toggle and navigation checks**: Switches `monochange_projects::color_mode::apply_mode` to `classList` mutations so `.is-mac` survives theme toggles, replaces stray Tailwind gray/red/green utilities in `app.rs` with Ultraviolet tokens, and fixes the `.book-menu-button` selector in `scripts/verify-web-navigation.ts`.

#### Bump serde_json to 1.0.157

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #955](https://github.com/monochange/monochange/pull/955)

Updates the app and extension lockfiles to serde_json 1.0.157, which fixes RUSTSEC-2026-0650 (stack overflow parsing untrusted input) and RUSTSEC-2026-0649 (RawValue validation bypass).

## 0.6.0

### 💥 Breaking Change

#### Speed up web app cold startup, asset delivery, SSR caching, and WASM bundle size

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #943](https://github.com/monochange/monochange/pull/943)

Adds compile-time book and search-index pre-rendering (`app/crates/monochange_app/build.rs`), parallelized in-memory static asset caching (`monochange_app::static_assets::StaticAssets`) with precompressed `.br`/`.gz` negotiation and `ETag`/`If-Modified-Since` 304 handling, anonymous public-route SSR response caching (`monochange_app::ssr_cache::SsrCache`), and `build_router_with_assets` so server startup overlaps route discovery and asset preloading with database initialization.

Also slims both browser WASM bundles via `app/.cargo/config.toml` (`-Zlocation-detail=none`, `-Zfmt-debug=none`), `#[lazy_route]` home splitting, moving server-only dependencies (`leptoskit_rpc`, `chrono`, `tracing`, `url`, `schemars`) under `[target.'cfg(not(target_arch = "wasm32"))'.dependencies]` and removing `leptoskit_rpc/web` from the `hydrate` feature, splitting `monochange_shared::client_types`, subsetting critical fonts, optimizing PNGs and `.ico` compression, and caching GitHub App RSA keys/JWTs and feedback CORS origin lookups while parallelizing organization repository verification.

### 🚀 Feature

#### Add book search and heading outlines to the book API

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #940](https://github.com/monochange/monochange/pull/940)

The book now has a `search_book` server function (`POST /api/search_book`, tag `book`). It takes `{ "query": "…" }` and returns up to 20 `BookSearchHit { chapter, section, heading, href, snippet }` values. Every term in the query has to match. Results are ranked by matches in the chapter title, then section headings, then body text, with at most four hits per chapter. `href` links to the heading anchor, and `snippet` is plain text centred on the first match. Queries shorter than two characters return nothing. Queries are capped at 100 bytes and eight terms, and the anonymous server-function rate limit applies.

`monochange_app::book` adds `BookIndex`, which holds the navigation (`navigation: Vec<ChapterLink>`) and a private search index, with `BookIndex::search(query, limit)`. Build it with `Book::read_indexed(files) -> Result<(Book, BookIndex), String>`, or use the process-wide `compiled_index()` that sits beside `compiled_book()`. `Book` and `Book::read` are unchanged.

The DTOs in `monochange_shared::book` gain fields that are additive and default when missing, so the extension, which shares the crate, needs no changes:

- `ChapterLink.depth` records how deeply a chapter is nested in `docs/src/SUMMARY.md`.
- `BookChapter.headings` lists `BookHeading { level, text, id }` for the chapter's headings, in order.

Rendered chapters now include:

- heading anchor links;
- a language label and copy button on every fenced code block;
- a `table-wrap` scroll container around tables;
- TOML highlighting, from a bundled `syntaxes/toml.sublime-syntax` grammar.

The ammonia allow-list adds `button[type]` and `aria-label` for these. `docs/src/SUMMARY.md` splits the old "User Guide" part into "Get started", "Core concepts", "Feedback", and "Advanced". Chapter order and URLs are unchanged.

### 🐛 Fixed

#### Accelerate web app SQLite/API paths and CI/local build times

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #944](https://github.com/monochange/monochange/pull/944)

- **Batched velocity backfills & indexed project lookups (`monochange_app_db`)**: Batch merged-PR velocity backfills inside a single SQLite transaction (`record_merged_pull_requests_batch`, `recent_merged_timestamps_batch`) and switch organization/repository lookups in `projects` to covering-index queries.
- **Pooled HTTP clients, release-cut scan caching & static-asset auth bypass (`monochange_app_api`)**: Reuse a shared non-redirecting `reqwest::Client` across preset AI model proxy/CI-decide calls, parallelize and cache per-repository high-velocity release-cut scans with webhook invalidation, and bypass JWT/SQLite session resolution in `principal_middleware` for static public assets even when browsers send session cookies.
- **Faster CI, Docker, and local Rust builds**: Set `debug = "line-tables-only"` in `[profile.dev]`, drop unused `monochange_app_feedback` from `monochange_integration_tests`, enable ThinLTO on `app/` native release builds, share `rust-cache` keys and pnpm caches across CI jobs, reuse the attested CLI release binary in `publish.yml`, install prebuilt `mdbook` with path filters in `docs-release.yml`, and build `monochange` once in `devenv.nix` lint/fix scripts.

## 0.5.5

### 🐛 Fixed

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

#### Reconcile legacy installation account IDs on resync and harden org binding

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #934](https://github.com/monochange/monochange/pull/934)

Existing GitHub App installations recorded before `installations.github_account_id` existed kept `NULL` in that column, causing `POST /api/hosted_ci_decide` to reject their GitHub Actions OIDC requests with `403 repository_not_installed` until an installation webhook arrived.

This change reconciles missing account IDs live against GitHub during dashboard resyncs and hardens installation-to-organisation binding without altering the CI-decide request path:

- **Dashboard reconciliation (`link_legacy_installations`)**: Visits any accessible installation missing either `organization_id` or `github_account_id` (capped at 20 GitHub lookups per request, with no retries and non-blocking error handling). A `200` from `GET /app/installations/{id}` fills `NULL` `github_account_id` through `link_installation_organization`, while a `404` or other failure leaves the row unchanged and `NULL` so revoked or uninstalled installations continue to fail closed.
- **Refuse conflicting links (`link_installation_organization`)**: Returns `LinkInstallationOutcome::AccountConflict` and writes nothing to `organizations` or `installations` when the installation already records a different `github_account_id` or is already linked to an organisation with a different `(provider, github_id)`, and likewise rolls back and writes nothing when the installation has vanished (`InstallationUnavailable`) or a GitHub account ID is non-positive (`InvalidAccount`). Emits a `tracing::warn!` carrying the installation ID only. Webhook deliveries (`sync_installation`) do not fail on a non-linked outcome, and dashboard resyncs do not mark repositories linked to the conflicting organisation.
- **Resolve-time defence in depth (`resolve_key_for_github_repository`)**: When an installation has a linked `organization_id`, verifies that the linked `organizations` row has `provider = 'github'` and `github_id = expected_owner_id`, returning `RepositoryModelLookup::OwnerMismatch` (403, zero provider calls) otherwise.

Existing installations start working with hosted CI-decide after one dashboard visit by someone with access to them, or after any installation webhook.

#### Document `[ci]` rigor, default-skip jobs, and `migrate ci-config`

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #926](https://github.com/monochange/monochange/pull/926)

The embedded configuration book and published `monochange.schema.json` now document the redesigned `[ci]` gatekeeper configuration, including the `default` and `rigor` reference tables (missing model verdicts falling back to the graph at every rigor, `strict`/`pedantic` preventing model vetoes on unowned files, and `pedantic` running jobs on unowned ignored edits such as README or changeset-only PRs), per-default GitHub Actions `if:` snippets, `--on-error run-all` behaviour for default-skip jobs, and the legacy-key migration table for `monochange migrate ci-config`.

- **Replace provisional CI threshold wording with held-out check results.** The `opencode-go-decision` threshold documentation in `monochange_config`, the generated `monochange.schema.json` schemas, and the configuration guide no longer describe the built-in `noul` defaults (`0.70` / `0.50` / `0.30` / `0.05`) as provisional or untuned. The docs now record that these defaults were checked post hoc against a 20-scenario held-out set with no missed must-run jobs at `balanced`, `strict`, or `pedantic` (with `lenient` not covered and a tuned flat `0.65` vector rejected), link to `evals/ci-gatekeeper/report-decision-v2.md`, recommend the default model `gpt-6-luna-decision`, and keep the advice to pin `[ci.model.thresholds]` for stable behaviour. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #938](https://github.com/monochange/monochange/pull/938)

#### Prevent debug WASM hydration from overflowing the 1 MiB shadow stack

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #932](https://github.com/monochange/monochange/pull/932)

Debug web builds (`leptoskit dev` and `build:web` without `--release`) previously trapped during client hydration with `RuntimeError: memory access out of bounds` on every route in both the website (`monochange_app`) and projects (`monochange_projects_web`) browser entries. Because `tachys` implements `RenderHtml::hydrate_async` as unboxed async state machines across nested static view tuples, unoptimized (`opt-level = 0`) frames from `wasm-bindgen`'s `future_to_promise` through `hydrate_from_async` into `NavBar` accumulated more than the default 1 MiB (`1,048,576` B) shadow stack and underflowed `__stack_pointer`, leaving global 0 corrupted for all subsequent WASM calls.

`NavBar` in `monochange_projects` now erases its view tree at the component boundary with `.into_any()` (heap-boxing its `hydrate_async` future), and both browser `hydrate()` entrypoints (`monochange_app` and `monochange_projects_web`) wrap `leptos::mount::hydrate_from_async(...)` in `Box::pin(...)` so the outer `wasm-bindgen` async wrapper frames no longer carry the root view future on the shadow stack. This keeps the default 1 MiB shadow stack and initial linear memory footprint unchanged, shrinks the largest debug shadow stack frames from `209.4 KiB` / `195.0 KiB` to `50.5 KiB` / `44.5 KiB` (and release frames from `94.2 KiB` / `86.7 KiB` to `9.9 KiB` / `6.4 KiB`), and adds a unit test (`navbar_erases_its_view_type_at_the_component_boundary`) to catch regressions.

## 0.5.4

### 🚀 Feature

#### Support frozen release cuts, sync bridge commits, and banner updates in the hosted app

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #924](https://github.com/monochange/monochange/pull/924)

The monochange GitHub App now accepts cut release branches (`<prefix>/release/<cut_id>`), sync branches (`<prefix>/sync-release`), and frozen cut base branches (`release/<cut_id>`), validates base commit ancestry via GitHub's compare API when `allow_base_ancestor` is set, supports multi-parent bridge commits (`additional_parents`) for `sync.mode = "merge_pr"`, patches sticky Cut PR status banners without mutating branches (`banner_only`), and comments on and closes HMAC-verified superseded Cut PRs (`supersede_pr_number`).

In `monochange.dev`, connected repositories that merge more than 1 PR every 10 minutes on average for at least an hour within a 24-hour window (7+ merged PRs in any 60-minute sliding window) now surface a dashboard suggestion card offering both a one-click **Open setup PR** action (`monochange/enable-release-cuts`) and a **Copy prompt for agent** button with an inline preview. The documentation book now includes an in-depth frozen release cuts guide with diagrams and `SyncRelease` / `OpenSyncRequest` step references.

#### Register the website from the pinned file routes

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #890](https://github.com/monochange/monochange/pull/890)

`monochange_app` now enables the pinned leptoskit `router` plugin for the website. `src/routes/` is the source of truth and the committed `src/routes.rs` supplies the typed `Route` enum, hrefs, recognition, and the website HTTP paths the server registers. Registration goes through the toolkit's SSR listing helper, while each generated path reuses the render metadata discovered from the Leptos tree so Suspense streaming and lazy-route preloads are unchanged. Projects listings and the single server-function registration stay as they were.

The pinned generator writes a trailing catch-all as `/{*name}` without its static prefix, so the book route expands narrowly to `/book` and `/book/{*chapter}`; the raw `/{*chapter}` would swallow `/pkg` and the malformed router aliases. The Leptos route tree still renders every screen, because the generated native renderer cannot carry SSR resources, named forms, or per-route wasm chunks.

After adding a website route file, run `leptoskit plugin:router routes` from `app/` and commit the regenerated module. The route contract test checks that the website renderer can handle every registered path.

### 🐛 Fixed

#### Explain how trusted pub.dev packages publish from their own tag

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #911](https://github.com/monochange/monochange/pull/911)

The trusted-publishing, CI, and multi-package publishing guides now describe pub.dev's ref and event rule, the `deferred_to_tag` and `skipped_out_of_scope` statuses with each deferral reason, the pub.dev admin settings (repository, tag pattern, `push` and `workflow_dispatch` events, optional environment), which run publishes each package, and a workflow that starts a run for every release tag and dispatches each deferred tag. The `PublishPackages` and `PublishReadiness` references cover the same behaviour, the trusted-publishing agent skill matches it, and the 0.23 migration guide lists the configuration, JSON, and Rust updates.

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

## 0.5.3

### 🐛 Fixed

- **Align change classification reference documentation with bump alignment behavior.** Updated `docs/src/reference/change-classification.md` so the changeset-policy bump-alignment section matches the implementation: every attached changeset target that resolves a bump (any scalar type, including types defaulting to `none`, or any table declaring `bump` or `type`, even alongside `version`) is checked against the package's classified recommendation, while only explicit-version targets omitting both `bump` and `type` skip alignment. Also documented the Rust syntax analyzer's inert-attribute stripping, compatible attribute handling, and dyn-compatibility-aware defaulted trait-item classification. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #918](https://github.com/monochange/monochange/pull/918)

#### Allow developer-only app releases in image smoke and deployment checks

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #920](https://github.com/monochange/monochange/pull/920)

`app/deploy/verify-image.sh` and `.github/workflows/app.yml` previously assumed every `monochange_app` version writes a website-stream `app/public/releases/<version>.json` artifact. Releases carrying only `default`-stream (`website_developer`) changesets intentionally write `app/developer-changelog.md` without adding a website-stream release file, which caused the `app-ci` `docker` smoke check and production release verification to fail with HTTP 404.

`scripts/resolve-app-release-notes.ts` now validates `app/public/releases/*.json`, `app/changelog.md` parity, and (during deployment) the release record to determine the expected website release-notes version: website-stream releases still require and verify their exact `<version>.json` and `/changelog` entry, while developer-only releases verify `/health` against the new app version and check the latest published website release JSON and `/changelog` card.

## 0.5.2

### 🐛 Fixed

#### Explain how to recover when a hosted release pull request fails verification

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #915](https://github.com/monochange/monochange/pull/915) · _Related issues:_ [#138](https://github.com/monochange/monochange/issues/138)

Hosted `OpenReleaseRequest` updates (`POST /api/hosted_release_request` and `POST /api/release-requests`) that reject an open pull request with HTTP 422 (`GitHubAppError::UnboundPullRequest`) now explain why verification failed and how to recover: the pull request was not created by this deployment's verified flow (for example, it predates release-PR verification, was opened by a user or another bot, or the deployment's signing secret changed), and operators recover by closing that pull request once and re-running the release workflow so monochange opens a verified one.

The verification checks (`verify_identity` and `verify_binding`), HTTP 422 status code, and `GitHubAppError::UnboundPullRequest` variant are unchanged. `app/DEPLOY.md` now documents the one-time close-and-recreate step for open release pull requests in the `monochange_app` 0.5.0 operator release notes and beside `JWT_SECRET`.

## 0.5.1

### 🐛 Fixed

#### Stop the release image check failing on a large changelog

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #909](https://github.com/monochange/monochange/pull/909)

`app/deploy/verify-image.sh` matched the served changelog by piping `printf` into `grep -q`. Once that page grew past the 64 KB Linux pipe buffer, grep could exit on its first match while the writer still had bytes to send; the resulting `EPIPE` failed the script under `pipefail` even though the version was present. The match now reads a here-string, so no pipe can break, and the comment states the rule instead of the previous partial fix.

`app-ci` now passes the workspace version from `app/Cargo.toml` to the script. Pull requests and merge-queue runs therefore exercise the release identity and changelog checks that previously ran only during a real release deploy, so a regression here fails before the release instead of during it.

## 0.5.0

### 💥 Breaking Change

#### Build each web frontend with the pinned leptoskit CLI and assemble one site

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)

The website and projects browser entries now build through their own `leptoskit.toml` with the provenance-verified `leptoskit` CLI, replacing the cargo-leptos pipeline in CI and the deployment image. Both configs name the shared `monochange_app` backend and select their own browser package, and `leptoskit.workspace.toml` at the repository root declares website (landing), projects (product), native (product), and extension (product).

The projects browser package is the dedicated `monochange_projects_web` cdylib, which owns the product route tree (`#[lazy_route]` pages) and the wasm-bindgen `hydrate` export; `monochange_projects` stays the shared product library (components, server functions, embedded feedback) with no cdylib and no `web`/`native` feature pair. The split is load-bearing for size, not naming: `#[lazy_route]` emits `#[no_mangle]` wasm-split exports in the crate that declares them, and those exports are linker roots in every browser bundle that compiles the crate. With the routes in the shared library, the website bundle retained the whole product route code (~824 KiB raw) as unreachable-but-exported functions; with the dedicated entry crate, the website client carries none of it. The website backend still renders the product route tree server-side through a host-only dependency on the entry crate, and the projects bundle loads `/pkg/projects/monochange_projects_web.js`.

Before (CI and Docker):

```bash
cargo leptos --manifest-path crates/monochange_app/Cargo.toml build --release --split
pnpm node scripts/minify-split-loader.ts --site-root app/target/site
find /site/pkg -type f \( -name '*.wasm' -o -name '*.js' -o -name '*.css' \) \
  -exec sh -c 'gzip -9 -k "$1" && brotli -q 11 -c "$1" > "$1.br"' _ {} \;
```

After:

```bash
# Resolves the CLI from [workspace.metadata.bin] and verifies the Git pin,
# builds both frontends into fresh scratch outputs under
# .monochange/local/web-build/<run>/, and only after both builds pass their
# own bundle reports and budgets publishes one validated tree at
# app/target/site. Docker and CI run the same build-then-publish sequence.
devenv shell build:web --release
```

The tooling plugin declared under `[[plugins]]` in both web configs runs inside each build, before release precompression: it compiles the shared Tailwind input to the entry CSS (the leptoskit build produced no CSS on its own), minifies the wasm-split loader and each entry's wasm-bindgen glue through the guarded `scripts/minify-split-loader.ts` (restoring cargo-leptos `js-minify` parity for the main `{output_name}.js`), and leaves each frontend's finished bundle in its own scratch output. After both builds succeed, `scripts/leptoskit-plugin/publish-web-site.ts` assembles the bundles under `pkg/site/` and `pkg/projects/`, so both entries share one deployment without colliding split manifests or chunk names, and promotes the validated tree. Missing tools fail the build loudly; run `leptoskit doctor` to check a build environment. The plugin resolves as `leptoskit-plugin-monochange-web-assets` on PATH (the devenv profile provides it; provide the same symlink in other environments).

The server composes both SSR route sets in one registration — `leptos_routes_with_context` receives the merged route listings of both trees, so `/api` server functions register exactly once — and renders the entry scripts, stylesheet, and split manifest of the frontend that owns the request path. leptos 0.9's `HydrationScripts` caches entry names process-globally, so the composition renders per-frontend hydration scripts explicitly; the emitted markup matches upstream for each entry. Because the router intercepts same-origin anchor clicks, links that cross between the website and projects entries render with `target="_self"`, forcing the real document navigation that loads the other bundle.

The committed size gate (`scripts/website-size.ts check`) uses the maintainer-approved two-entry baseline, including the deployed WOFF2 fonts. Named assets retain individual 5% guards, anonymous split chunks have a 5% aggregate guard within each namespace, and the combined transfer total retains its 1% tolerance. Route-hash changes preserve comparisons; missing or ambiguous assets fail instead of being skipped. Compatibility mappings also support older flat baselines. The raw benchmark budgets (`scripts/benchmark-website.ts`) no longer count precompressed `.br`/`.gz` twins, and every frontend's eager entry wasm is checked against the eager budget by name.

The Docker image builds the pinned CLI from the same Git revision instead of installing a release archive, installs binaryen for `wasm-opt`, and keeps the Monosecret privilege drop, no-new-privileges, SQLite volume, secret mounts, `/health`, and Class B APIs unchanged. `scripts/lint-leptoskit.sh` now resolves the CLI through the shared `scripts/leptoskit-cli.sh` helper, so lint, build, and workspace commands use one pin implementation.

#### Separate projects from repository connection and share client sessions

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #886](https://github.com/monochange/monochange/pull/886)

> Rebuild native hosts for the new sign-in plugins and migrate product links to `/projects`.

Move the browser workspace into `monochange_projects` at `/projects`, with its own navigation. `/dashboard` retains GitHub repository connection; existing organization, project and feedback links redirect into projects. Mount `/connect` and `/account` for client consent and revocation against the existing cookie authority. `connect_request` returns the validated `denial_url`; approval forms submit only `client`, `redirect_uri`, `code_challenge`, and `state`.

```text
Before: /dashboard/acme/projects/widget
After:  /projects/acme/projects/widget

Repository connection: /dashboard
```

Native and extension consumers use `monochange_shared::ApiClient` rather than demo RPC endpoints. Native plugin declarations add crypto, web-auth, and linking alongside HTTP and secure-store: rebuild native hosts before distributing this update. This requires a new native binary, not an OTA-only update.

Register the exact URL returned by the installed extension's `identity.getRedirectURL()` in `MONOCHANGE_EXTENSION_REDIRECT_URIS` before testing or distributing extension login. The Firefox ID remains configured; Chromium unpacked IDs depend on the installation. There is no wildcard callback registration.

### 🚀 Feature

#### Add the shared client-session handoff and one authorization resolver

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #885](https://github.com/monochange/monochange/pull/885)

Every authorization path in the web app now funnels through one resolver (`monochange_app_api::sessions`), which distinguishes a browser cookie principal from an opaque client-token principal and never falls back to a cookie when an `Authorization` header is present. The principal middleware resolves every request once — SSR pages and API calls alike, so a signed-in cookie renders the dashboard signed in — and answers 503 (in the Leptos server-function error encoding on server-function paths) when the resolver itself fails, instead of reading a database outage as an anonymous or invalid session.

New additive schema in `monochange_app_db`: `users.session_epoch` (default 0) plus `client_grants` (hashed one-time codes bound to user, client, exact redirect, PKCE challenge, and epoch) and `client_sessions` (hashed opaque `mcd_` tokens). No secrets are stored, only SHA-256 hashes; codes are consumed by an atomic `DELETE ... RETURNING`, so a wrong verifier, client, or redirect still burns the code.

Browser handoff: `POST /connect/approve` accepts a browser-only, same-origin form post, validates the exact registered redirect and PKCE input, and 303-redirects with only an opaque code and state. `POST /api/client-sessions/token` exchanges code + verifier for a scoped client session; `POST /api/client-sessions/revoke` self-revokes idempotently. All handoff responses, including failures, are `Cache-Control: no-store` with a 4 KiB body cap. The token endpoint accepts a missing `Origin` (native guests) and the extension runtime origins `chrome-extension://` / `moz-extension://`; every web origin — including the registered `https` redirect's origin, which is only the loopback capture address — is rejected without burning the code.

New browser-only server functions: `connect_request` (consent preview), `list_client_sessions`, `revoke_client_session`, and `sign_out_everywhere`, the last of which increments the user's epoch, deletes all their grants and client sessions, and clears the host-only cookie. State-changing session calls require the site's own `Origin`.

Device clients (native/extension) may call `get_session`, `list_organizations`, `organization_overview`, `project_overview`, and `get_website_releases` with their bearer token, and revoke themselves; every other server function is browser-only (403). A presented bearer that fails verification answers 401 on the server-function surface and never falls back to the cookie behind it; a forged cookie keeps the existing browser signed-out error. Existing ordinary logout behavior is unchanged; sign-in now mints the browser JWT at the user's current epoch. JWTs issued before this change keep working until the first `sign_out_everywhere` bumps the epoch.

The shared `monochange_shared` client (`client` feature) is credential-stateless: `ApiClient::with_bearer` restores a credential from the platform's secure store, `exchange` returns the new `ClientSession` for the caller to persist (and sends no `Authorization` header even when the client carries a stale bearer), and `revoke` acts on the caller-supplied bearer. Its `Transport` trait uses native async methods without a `Send` future requirement, so wasm and extension transports that hold `JsValue` handles across `await` can implement it.

Redirect allowlists are plain public environment config resolved once at startup, following the existing `AppState` pattern: `MONOCHANGE_NATIVE_REDIRECT_URIS` (default `dev.monochange.app:/auth/native/return`, validated by the upstream `leptoskit_plugin_web_auth` return-address helper) and `MONOCHANGE_EXTENSION_REDIRECT_URIS` (empty by default, so no extension can connect until its exact `https` redirect is configured).

#### Serve client sign-in as leptoskit RPC

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #902](https://github.com/monochange/monochange/pull/902)

Native guests and the browser extension now exchange their one-time connection code and sign out through leptoskit RPC operations, beside the product reads the shared `ApiClient` already calls as server functions:

| Operation               | Route                             | Arguments                         | Result          |
| ----------------------- | --------------------------------- | --------------------------------- | --------------- |
| `client_session_token`  | `POST /api/client_session_token`  | `{"request": ClientTokenRequest}` | `ClientSession` |
| `client_session_revoke` | `POST /api/client_session_revoke` | `{}` with the session's bearer    | `null`          |

Both run the REST routes' cores, `monochange_app_api::client_auth::exchange_code` and `revoke_bearer`, so the code is still burned before the verifier, client, and redirect are checked, a web `Origin` is refused without burning it, and a repeated revocation succeeds. A new `handoff_gate` keeps every answer `no-store` and the 4 KiB body limit; failures answer with the handoff statuses and a `{"status": 400, "error": "invalid handoff request"}` body. `HandoffError::status` and `HandoffError::message` are now public.

`monochange_shared::ApiClient::exchange` and `revoke` call the RPC operations and fall back to `POST /api/client-sessions/token` and `/revoke` when a site answers `404`, so new clients keep working against a site deployed before this change. The REST routes stay for clients released before it.

#### Serve the embedded feedback protocol as leptoskit RPC

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #902](https://github.com/monochange/monochange/pull/902)

The feedback SDK, connected-worker, and hosted-frame calls are now leptoskit RPC operations, published with `#[api]` and JSON Schema beside the website's other server functions. Each is a `POST /api/<operation>?project={project}` whose named JSON arguments also carry `project`:

| Operation                           | Arguments                                 | Replaces                                   |
| ----------------------------------- | ----------------------------------------- | ------------------------------------------ |
| `feedback_sdk_session`              | `project`, `input: {user_id, surface}`    | `POST /api/v1/feedback/{project}/sessions` |
| `feedback_sdk_suggestions`          | `project`, `input: {text}`                | `POST …/suggestions`                       |
| `feedback_sdk_create_conversation`  | `project`, `input: {kind, message, ...}`  | `POST …/conversations`                     |
| `feedback_sdk_conversation`         | `project`, `id`                           | `GET …/conversations/{id}`                 |
| `feedback_sdk_conversation_message` | `project`, `id`, `input: {body, version}` | `POST …/conversations/{id}/messages`       |
| `feedback_sdk_submit`               | `project`, `input: {conversation, ...}`   | `POST …/items`                             |
| `feedback_sdk_item`                 | `project`, `id`                           | `GET …/items/{id}`                         |
| `feedback_sdk_reply`                | `project`, `id`, `input: {body}`          | `POST …/items/{id}/messages`               |
| `feedback_sdk_vote`                 | `project`, `id`, `voted`                  | `PUT` / `DELETE …/items/{id}/vote`         |
| `feedback_worker_pair`              | `project`                                 | `POST …/workers/pair`                      |
| `feedback_worker_claim`             | `project`                                 | `POST …/workers/claim`                     |
| `feedback_worker_heartbeat`         | `project`, `id`, `input`                  | `POST …/jobs/{id}/heartbeat`               |
| `feedback_worker_result`            | `project`, `id`, `input`                  | `POST …/jobs/{id}/result`                  |
| `feedback_iframe_session`           | `input: {project, ...}`                   | `POST /api/feedback/iframe-session`        |

A new `sdk_gate` middleware gives the cross-origin operations the same CORS policy as the REST routes: the `?project=` query names the project whose registered origins are allowed, because a browser preflight carries no body, and an operation rejects arguments that name a different project with `400 invalid_input`. Responses are `no-store`, quota failures keep `429` with `Retry-After`, and failures keep their REST statuses with a `{"status", "code", "message"}` body. The bearer-session gate no longer treats integration, client, or worker tokens on these paths as website sessions.

`monochange_app_api::embedded_api::rpc` exposes each call over a request's headers, so the RPC and REST transports run the same handlers, and the REST routes stay as aliases for SDKs released before the RPC operations. The embedded inputs (`SessionInput`, `SuggestInput`, `DraftInput`, `MessageInput`, `SubmitInput`, `ReplyInput`, `Heartbeat`, `WorkerResult`, and the frame's `SessionInput`) are now public with `Serialize` and `schemars::JsonSchema`, and `embedded_api::cors_for_project` applies a project's origin policy without a path.

#### Serve hosted release operations as leptoskit RPC

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #901](https://github.com/monochange/monochange/pull/901)

The hosted release commit, release pull request, and workflow dispatch that the monochange CLI requests from CI are now leptoskit RPC operations, published with `#[api]` beside the website's other server functions:

| Operation                  | Route                                | Arguments                                    | Result                           |
| -------------------------- | ------------------------------------ | -------------------------------------------- | -------------------------------- |
| `hosted_release_commit`    | `POST /api/hosted_release_commit`    | `{"request": HostedCommitRequest}`           | `HostedCommitResponse`           |
| `hosted_release_request`   | `POST /api/hosted_release_request`   | `{"request": HostedReleaseRequest}`          | `HostedReleaseResponse`          |
| `hosted_workflow_dispatch` | `POST /api/hosted_workflow_dispatch` | `{"request": HostedWorkflowDispatchRequest}` | `HostedWorkflowDispatchResponse` |

```text
# before: the REST alias takes the payload as the whole body
POST /api/release-commits
{"provider": "github", "owner": "monochange", "repository": "monochange",
 "branch": "monochange/release/release", "base_commit": "5ec01968",
 "subject": "chore(release): prepare release",
 "files": [{"path": "changelog.md", "content": "# Changelog\n\n## 0.22.0\n"}]}

# now: the RPC operation wraps the same payload in `request`
POST /api/hosted_release_commit
{"request": {"provider": "github", "owner": "monochange", "repository": "monochange",
 "branch": "monochange/release/release", "base_commit": "5ec01968",
 "subject": "chore(release): prepare release",
 "files": [{"path": "changelog.md", "content": "# Changelog\n\n## 0.22.0\n"}]}}
```

A new `machine_gate` middleware verifies the workflow's GitHub Actions OIDC token or `MONOCHANGE_TOKEN` before the body is read, so an unauthenticated caller still cannot make the server buffer a release payload, and raises the body limit to each operation's own (8 MiB for release commits). Failures keep the REST statuses (`400`, `401`, `403`, `404`, `409`, `413`, `422`, `502`, `503`) with a `{"status": 409, "message": "..."}` JSON body.

`POST /api/release-commits`, `POST /api/release-requests`, and `POST /api/workflow-dispatches` stay as aliases for CLIs released before the RPC operations, and both transports run the new `monochange_app_api::release_api::release_commit`, `release_request`, and `monochange_app_api::workflow_api::workflow_dispatch` cores. `release_api::Caller` and `release_api::authenticate` are now public for the gate.

With the `schema` feature, `monochange_core` now derives `schemars::JsonSchema` for `HostedReleaseRequest`, `HostedReleaseResponse`, `SourceChangeRequest`, `SourceChangeRequestOperation`, `SourceChangeRequestBodyTruncation`, and `CommitMessage`, so the RPC specification describes every hosted operation's arguments and results. The derives are opt-in and change no serialized shape or default-feature API, but the API classifier treats an attribute change on an existing public type as a modified item, so `monochange_core` takes a major bump, which the pending `github-release-cap-settings` change already requires.

#### Dispatch GitHub Actions workflows through the monochange app

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #866](https://github.com/monochange/monochange/pull/866)

`monochange gh workflow run` dispatches a workflow in a connected repository without a personal access token. The command mirrors the useful part of `gh workflow run`:

```bash
monochange gh workflow run release.yml --repo monochange/actions --ref main
monochange gh workflow run release-pr-merge.yml --repo monochange/actions -f pull_request=103
```

A GitHub Actions job authenticates with its OIDC token by granting `id-token: write`; local runs use `--hosted-auth token` and a deployment `MONOCHANGE_TOKEN`. The monochange app checks that an OIDC caller and the target repository belong to the same GitHub App installation, so an organisation repository can dispatch a sibling repository's release workflow while other installations remain isolated. `--dry-run` validates the target without starting a run, and `--field KEY=VALUE` passes workflow inputs.

The new `HostedWorkflowDispatchRequest` and `HostedWorkflowDispatchResponse` types expose the same contract to other clients. `publish.yml` now uses the command to refresh the `monochange/actions` release PR after a CLI release, replacing the `MONOCHANGE_ACTIONS_TOKEN` credential.

### 🐛 Fixed

- **Fix CI web build tool preparation and scratch paths.** The benchmark job now installs Tailwind before recording build-tool provenance, resolves the workspace-pinned esbuild through `pnpm exec`, and uses one repository-rooted `.monochange/local/web-build` scratch directory for both frontend builds and publication. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)
- **Reduce compressed browser module size.** Release web builds now remove compiler metadata and compare additional Binaryen optimizations before assembling and precompressing both browser entries. Each candidate must preserve the module's imports and exports, reduce the size gate's gzip transfer, and avoid increasing deployed gzip or brotli bytes. Invalid output and compiler failures stop the build. Rebuild both entries through the existing leptoskit web-assets plugin; the already-required `wasm-opt` supplies the optimization passes. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)
- **Explain configured IDs for same-name ecosystem packages.** The discovery guide now shows distinct configured IDs for packages that share a published name and explains configured-ID precedence over published-name fallback. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #889](https://github.com/monochange/monochange/pull/889)

#### Defer public document hydration and preserve button clicks

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)

The server selects deferred hydration for the public website routes and the signed-out projects landing page. The loader starts on interaction or an idle fallback after load, queues clicks on buttons outside forms, and awaits the browser entry's async hydration export before replaying those clicks in order. Links, native details, and form submissions retain their browser defaults. Signed-in projects and editable product pages continue hydrating eagerly.

Deploy the server and both browser entries together: the loader now awaits `hydrate_from_async()` so lazy routes attach before replay. Deferred documents omit entry and lazy-chunk preloads to keep WASM work off the initial rendering path.

#### Make manual and CI website rollouts one data-preserving serialized transaction

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #894](https://github.com/monochange/monochange/pull/894)

`monochange-deploy` now owns the deployment lock, an integrity-checked SQLite backup, exact version verification, and per-attempt recovery receipts for both manual and CI deployments. `ci-deploy` validates its wire boundary and delegates to the shared helper without nested locks or duplicate backups. Legacy `.env` settings fail closed without revealing input, and daily SQLite snapshots retain the 14-day policy only in a dedicated namespace.

Operators must reinstall all three helpers, install jq/sqlite3/util-linux/curl/gzip/coreutils and change the daily cron to `monochange-sqlite-backup --daily`. Move legacy optional `.env` settings into `app.env`, retaining only `MONOCHANGE_IMAGE` in `.env`. Manual calls require the full image SHA and stable version; use `--rollback` explicitly for older images. Use `--bootstrap` only for an empty new server; routine deployments now refuse a missing database. Recovery receipts distinguish desired/running/last-verified identity and preserve every release snapshot; no database is restored automatically.

The app CI workflow runs the installed-helper regression suite in an isolated Linux container. Fixed-path verification refuses host installation, and test/fixture changes trigger this check directly.

A daily retention failure reports an error while retaining the newly validated snapshot. Failed SQLite verification commands report the failing pragma without exposing database contents.

- **Document the feedback protocol's RPC operations.** The feedback widget guide's host-backend example now issues client sessions through `POST /api/feedback_sdk_session?project={project}` with `{"project", "input": {"user_id", "surface"}}`, matching the `@monochange/feedback` example. The REST `POST /api/v1/feedback/{project}/sessions` route still works. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #903](https://github.com/monochange/monochange/pull/903)

#### Explain GitHub release body limits and Rust settings migration

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #880](https://github.com/monochange/monochange/pull/880)

The GitHub automation guide now describes how oversized release notes retain complete entries and metadata, how continuation links fit within the size budget, and how to lower the release and PR limits. The 0.22 migration guide shows Rust callers how to initialize `ProviderReleaseSettings::max_body_chars`; existing TOML configurations need no changes.

- **Split the browser identity routes.** Login, connect, account, and OAuth callback now use separate lazy routes. The bundle-size check compares the callback chunk with the original callback baseline by route name, while the total budget continues to include all four chunks. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)

#### Declare backend ownership in each leptoskit application

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)

Both web configurations explicitly select the shared `monochange_app` server. Native and extension configurations explicitly disable backend discovery, so a host-packaging stub cannot be mistaken for an API server. Browser package selection remains in `build.client_package`.

```toml
# Website and projects web configurations
[build]
backend = true

# Native and extension configurations
[build]
backend = false
```

#### Enforce SDK initial-load budgets before publishing web assets

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)

Both web frontends now set the SDK's Brotli initial-load budget, so `build:web` and the deployment image stop before publication when either entry exceeds its limit. The measured initial loads leave approximately 5% headroom. The existing whole-site, per-file and raw-asset gates remain unchanged.

Website (`app/leptoskit.toml`):

```toml
[bundle]
budget_kib = 315
```

Projects (`app/projects/leptoskit.toml`):

```toml
[bundle]
budget_kib = 302
```

#### Move the leptoskit pin to the 2026-11-10 upstream revision

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #891](https://github.com/monochange/monochange/pull/891)

The web app, native workspace, browser extension, and the managed `leptoskit` CLI now build against one reviewed upstream commit, `fa3d29f8e8c837b19f92f1e9a95f699803543767` (upstream `main` captured on 2026-11-10), instead of the 2026-11-09 revision. Every direct dependency in the three workspaces and the root CLI pin name the same immutable full Git revision, and all three lockfiles resolve it, so `cargo generate-lockfile` retains the source. Before:

```toml
# Cargo.toml [workspace.metadata.bin]
leptoskit_cli = { version = "0.3.0", git = "https://github.com/leptoskit/leptoskit", rev = "a93214edc8e5f6c7999c628285093f15cf188639", locked = true, bins = ["leptoskit"] }
```

After:

```toml
# Cargo.toml [workspace.metadata.bin]
leptoskit_cli = { version = "0.3.0", git = "https://github.com/leptoskit/leptoskit", rev = "fa3d29f8e8c837b19f92f1e9a95f699803543767", locked = true, bins = ["leptoskit"] }
```

Reinstalling the lint CLI keeps the same provenance guard as before; only the revision moves:

```bash
cargo install --git https://github.com/leptoskit/leptoskit \
  --rev fa3d29f8e8c837b19f92f1e9a95f699803543767 --locked --force leptoskit_cli
```

The native workspace now pins `wasm-bindgen` to `=0.2.129` in `monochange_native_app`, matching the pins the web app and extension already carry. The pinned CLI embeds `wasm-bindgen-cli-support` 0.2.129, so a natively resolved 0.2.130 family would make the CLI reject the produced wasm. The native lock resolves the whole family at 0.2.129 with its paired `js-sys`/`web-sys` 0.3.106.

#### Resolve leptoskit from the upstream Git revision

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #884](https://github.com/monochange/monochange/pull/884)

The web app, native workspace, and browser extension now build against one reviewed upstream `leptoskit` commit instead of separate crates.io 0.3.0 copies. Every direct dependency in the three workspaces names the same immutable full Git revision, and every lockfile resolves that revision, so release preparation can run `cargo generate-lockfile` without moving a single `leptoskit*` source. Branch specs (`branch = "main"`) re-resolved to upstream's moving head during release lockfile refresh and drifted past the revision the managed CLI was verified against; the source guard then failed the release job. Upgrades are deliberate: change every manifest rev, the `[workspace.metadata.bin]` `leptoskit_cli` rev, and the three lockfiles together in one reviewed change.

`lint:leptoskit` now reads the same pinned revision from `[workspace.metadata.bin]`, verifies every `leptoskit*` lockfile source against it, and force-installs the CLI when the cached binary came from crates.io or another revision. A broad `.bin` cache restore can no longer leave the lint task running a stale same-version binary:

```bash
devenv shell lint:leptoskit
# manual equivalent:
cargo install --git https://github.com/leptoskit/leptoskit \
  --rev a93214edc8e5f6c7999c628285093f15cf188639 --locked --force leptoskit_cli
```

The web app additionally pins `wasm-bindgen` to `=0.2.129` (with its `js-sys`/`web-sys` family resolving to 0.3.106) to match the bindgen ABI the pinned CLI generates against. Floating `0.2` resolved 0.2.130, whose generated JS glue imports a `__wbindgen_externref_xform__` module specifier the served bundle does not provide, so every route failed hydration in the browser with `TypeError: Failed to resolve module specifier "__wbindgen_externref_xform__"` while the build and size budgets still passed. The extension already carried the same pin.

- **Compile navbar account-menu DOM work only for wasm.** The account menu's `close` method previously hid its browser-only DOM operations behind the repository's custom patch-coverage ignore markers. Host tests resolve the disclosure `NodeRef`s to `None` and return early, so those lines could never execute under native coverage, while Codecov did not honor the custom markers. The DOM work now lives behind the same `cfg(target_arch = "wasm32")` boundary already used by the route-change effect: native SSR and host tests keep the noop contract, browser behavior is unchanged, and the custom ignore markers are removed. The web navigation verification journey now also exercises the real desktop account disclosure (open, focus inside, Escape closes and restores focus), an Escape on an already-closed menu that does not steal focus, mobile Escape dismissal, and route-change menu/panel collapse. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)
- **Remove obsolete split modules from assembled web builds.** The web asset plugin now uses each entry's split manifest to remove obsolete WASM chunks and their compressed copies from that entry's namespace. Incremental builds retain chunks still named by the deployed manifest; an invalid manifest stops assembly before pruning. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)
- **Discover body fonts in the server-rendered head.** Both browser entries preload the existing Hanken 400 and 700 WOFF2 files with anonymous CORS. Browsers can request body and navigation fonts before the shared stylesheet finishes loading, shortening the HTML-to-stylesheet-to-font discovery chain. Deploy the updated server alongside the existing font assets at `/fonts/hanken-400.woff2` and `/fonts/hanken-700.woff2`. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)
- **Reduce shared stylesheet transfer overhead.** The web build drops unused selectors for the retired navigation and footer layouts, old homepage sections, and release-table icon wrappers from the shared stylesheet. Rebuild both browser entries to deploy the smaller CSS asset through the existing static-asset compression pipeline. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)
- **Track both web frontend budgets.** The website size gate now tracks each browser entry, its routes, the shared stylesheet, and deployed fonts against the approved dual-entry baseline. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)
- **Share JSON decoding for projects resources.** Projects route resources now decode their SSR JSON with the same byte-based decoder used by server functions. The JSON wire format remains unchanged, while duplicate WebAssembly decoders for the same response types can be eliminated. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)
- **Share the stylesheet between web entries.** The website and projects entries now load `/pkg/site/monochange_app.css`. Builds compile it from both frontends' source files and remove the obsolete projects stylesheet and its compressed copies from the assembled site. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)
- **Split the projects landing route.** The projects landing page and organization details now load separate browser chunks. This reduces each page's route transfer at the cost of additional shared code in the complete bundle. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)
- **Reduce shared project rendering code.** `ProjectCard` shares a type-erased render boundary across the workspace and organization routes while retaining normal hydration. Both callers consume its view directly. Decorative arrow SVGs use Leptos' inert markup representation. Header and workspace resource reads also borrow their results before selecting the fields needed for display. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)
- **Generate WOFF2 fonts during web builds.** The web asset plugin now requires `pyftsubset` with Brotli support. It generates deployable WOFF2 subsets from `app/public/fonts` and removes the copied TTFs from the assembled site. The devenv shell, CI, and Docker builder provide the required tool. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)

#### Patch url stack overflow advisory

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #906](https://github.com/monochange/monochange/pull/906)

Bump `url` from 2.5.8 to 2.5.9 in `Cargo.lock`, `app/Cargo.lock`, and `extension/Cargo.lock`. Cargo also moves `form_urlencoded` from 1.2.2 to 1.2.3, the version `url` 2.5.9 requires.

2.5.8 parses the path of a `blob:` URL as another URL and calls `Url::origin()` on it without a nesting limit, so 10,000 nested `blob:` prefixes overflow a 2 MiB thread stack and abort the process (RUSTSEC-2026-0592). 2.5.9 only takes the inner origin for `http`, `https`, and `file` schemes. Patch-level move inside the existing `url = "2"` requirement; no source changes.

- **Keep navigation verification browser cleanup bounded.** The navigation verifier writes its owned Chrome diagnostics to a temporary file. Browser helpers that inherit stderr no longer retain a pipe in the verifier after Chrome exits. Process-exit checks, cleanup deadlines and failure reporting remain enforced. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)

#### Publish the web site only after both frontends build and keep manifests fresh

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)

The leptoskit tooling plugin used to move each frontend's build output into the shared site tree inside `after_build` — which the leptoskit CLI runs before its bundle report and `bundle.budget_kib` check. A build the SDK's own budget rejected could already be visible at `app/target/site`, the SDK's report measured zero bytes because its files had been moved, and the merge-based assembly kept stale public files and chunks from earlier builds alive forever.

`build:web` now gives each build a fresh per-invocation scratch directory under the ignored `.monochange/local/web-build/<run>/`, so the SDK's report and budget always measure the real, complete scratch bundle. After BOTH builds succeed, `scripts/leptoskit-plugin/publish-web-site.ts` stages one deployment tree from those scratch outputs alone (both `pkg/` namespaces, the public assets, the WOFF2 fonts), verifies the two builds compiled byte-identical shared CSS, verifies every split manifest references only chunks that exist (and vice versa), precompresses the staged tree with upstream's gzip/brotli set, validates completeness, and promotes it over `app/target/site`. Any failure — build, validation, compression, or the promotion swap itself — leaves the last good published site byte-identical. The promotion is a two-rename directory swap; the window between the renames is documented in the publisher header (readers that open the site root in that instant see a missing directory), and the image copy only reads the tree after `build:web` exits.

One publication at a time owns a destination through an exclusive lease, `.<site>.publish-lease` beside the site root (`app/target/.site.publish-lease`). The lease appears with its owner record already in place. It holds the staging tree and the superseded tree, so a concurrent publication of the same site fails before it changes anything, and sibling destinations stay independent. The publisher never removes anything beside the site root by name pattern. If the swap and its rollback both fail, the last-good tree stays in `<lease>/previous` under the still-held lease, and the error names it. A post-commit failure to remove the superseded tree is a warning with a retained `.<site>.publish-retired-<token>` directory, not a failed publication, and later publications never touch it.

The publisher never guesses that an interrupted owner is dead. Every later publication fails closed, naming the owner, the retained trees, and the recovery command. After confirming that owner is not running anywhere, run that command. Recovery restores the last-good tree when the site root is absent. Otherwise it sets the retained tree aside as `.<site>.publish-retained-<token>` and never deletes it.

`app/crates/monochange_app/src/frontend.rs` reads split manifests fresh on every non-deferred render instead of caching them in a process-global `Mutex`: a manifest that was missing, invalid, or from the previous generation now reaches the very next request after publication or repair, including same-sized edits no size-keyed cache could observe.

`app/deploy/verify-image.sh` requests the actual dual-namespace image layout — `/pkg/site/*` and `/pkg/projects/*`, the shared stylesheet, both manifests with every chunk they reference, the fonts and shell-referenced public assets, and both gzip and brotli precompressed responses — instead of the retired flat `/pkg/monochange_app.*` URLs.

Docker, CI, and the devenv task use the same build-and-publish sequence, and their assembled-site checks assert the real layout (no duplicate stylesheet in `pkg/projects`, fonts and precompressed twins present).

##### Example

```bash
# Build both frontends into fresh scratch outputs, then publish one validated tree
devenv shell build:web --release
# Compare the published tree against the unchanged size baseline
pnpm node scripts/website-size.ts check --site-root app/target/site
# Only after an interrupted publication, once its named owner is confirmed gone
node scripts/leptoskit-plugin/publish-web-site.ts --site-root app/target/site --recover-abandoned-lease <token>
```

#### Build the deployment image with Binaryen 132 so the website hydrates

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #908](https://github.com/monochange/monochange/pull/908)

The `Dockerfile` no longer installs Debian bookworm's `binaryen` package (version 108) for `wasm-opt`. Binaryen before `version_110` writes every table export with index 0, so the release modules exported `__wbindgen_externrefs` as the fixed-size function table, and the wasm-bindgen glue threw `RangeError: WebAssembly.Table.grow(): failed to grow table by 4` before any page hydrated. The image now installs the statically linked `wasm-opt` from the Binaryen `version_132` release, verified against its SHA-256 digest: the same Binaryen release devenv provides.

`app/deploy/verify-image.sh` now copies both shipped main modules (`pkg/site/monochange_app_bg.wasm` and `pkg/projects/monochange_projects_web_bg.wasm`) out of the running container and checks them with `scripts/check-wasm-externref-table.ts`, which fails unless `__wbindgen_externrefs` refers to an externref table that can grow by at least 4. The `app-ci` `docker` job and the `app` deployment job set up Node 24 to run it.

#### Keep operator settings across website deployments and explain failed rollouts

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #892](https://github.com/monochange/monochange/pull/892)

`/usr/local/bin/monochange-deploy` rewrites `/opt/monochange/.env` with the image tag on every rollout, so any setting stored there, such as `MONOCHANGE_FEEDBACK_MODEL`, disappeared at the next deployment. The Compose file now loads optional, non-secret runtime settings from `/opt/monochange/app.env`, which no deployment touches:

```yaml
services:
  app:
    env_file:
      - path: /opt/monochange/app.env
        required: false
```

`MONOCHANGE_FEEDBACK_MODEL` and `MONOCHANGE_FEEDBACK_COMPLETIONS_URL` are no longer interpolated from `.env`; set them in `app.env` instead. The app's defaults are unchanged.

The deploy helper moves out of `harden-droplet.sh` into `app/deploy/digitalocean/monochange-deploy.sh`, so the running server can be updated without rerunning the hardening. It now waits up to 120 seconds for `/health` instead of giving up after 20 attempts one second apart, and when the app never becomes healthy it prints `docker compose ps app` and the last 60 lines of the app's startup log, so the Actions log names the cause (for example a missing `TOKEN_ENCRYPTION_KEY`). `harden-droplet.sh` also installs `ci-deploy.sh` as `/usr/local/bin/monochange-ci-deploy` and refuses to run unless both helpers sit beside it.

Operators apply this once on the existing Droplet before the release that carries it deploys:

```bash
scp -F app/deploy/digitalocean/ssh_config app/deploy/digitalocean/docker-compose.yml monochange-production:/opt/monochange/
scp app/deploy/digitalocean/monochange-deploy.sh app/deploy/digitalocean/ci-deploy.sh root@167.172.51.148:/root/
ssh root@167.172.51.148 'install -o root -g root -m 0755 /root/monochange-deploy.sh /usr/local/bin/monochange-deploy \
  && install -o root -g root -m 0755 /root/ci-deploy.sh /usr/local/bin/monochange-ci-deploy \
  && rm /root/monochange-deploy.sh /root/ci-deploy.sh'
```

`app/DEPLOY.md` is reorganised around the release path: a release-day checklist, per-release operator notes (the required `TOKEN_ENCRYPTION_KEY` field from 0.4.0 and the GitHub App **Actions: Read and write** permission that hosted workflow dispatch needs), the automated `app.yml` deployment step by step, recovery and rollback for a failed rollout, and every optional runtime setting. The shared release-notes guide now names `app.yml`, not `ci.yml`, as the workflow that deploys the website.

#### Serve the wasm-bindgen externref helper before hydration

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #883](https://github.com/monochange/monochange/pull/883)

cargo-leptos 0.3.6 hides the `reference-types` feature so wasm-bindgen will not rewrite split modules. wasm-bindgen 0.2.130 still emits this import in `monochange_app.js`:

```js
import * as __wbindgen_externref_xform__ from "__wbindgen_externref_xform__";
```

Browsers reject that bare specifier, so `hydrate()` never runs. The document shell now declares an import map before the hydration module:

```html
<script type="importmap">
	{"imports":{"__wbindgen_externref_xform__":"/wbindgen-externref-xform.js"}}
</script>
```

`app/public/wbindgen-externref-xform.js` exports `__wbindgen_externref_statics_end` as `1028`, the same boundary the generated glue uses when it leaves the four reserved externref slots (indices 1024 through 1027) alone. A site build must keep serving that file from the site root.

#### Minify the wasm-split loader in release builds

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #886](https://github.com/monochange/monochange/pull/886)

The website release build now minifies `pkg/__wasm_split.*.js` — the loader module that maps every lazy route to its WASM chunks — before the site is packaged. cargo-leptos `js-minify` covers the main `monochange_app.js` glue only, so the loader kept its per-chunk route comments and full identifiers and failed the committed bundle-size gate (2,234 gzip bytes versus the 1,789-byte baseline, above the 5% per-file allowance). After minification the loader ships at 1,484 gzip bytes (6.9 KB raw, down from 26.3 KB), within every gate with no baseline, tolerance, or exclusion change.

The step is part of the release pipeline, not a manual chore: app CI runs it between `cargo leptos build --release --split` and the size/Lighthouse checks, and the Docker release builder runs it before the site is copied out and precompressed, so the deployed gzip/brotli siblings always match the gate-measured bytes. The upstream `leptoskit build --release` web build emits the same loader shape; pass its output directory to the script's `--site-root` when building that way:

```bash
cargo leptos --manifest-path app/crates/monochange_app/Cargo.toml build --release --split
pnpm node scripts/minify-split-loader.ts --site-root app/target/site
```

The workspace permits the install script for `esbuild@0.28.2` through pnpm's `allowBuilds` setting so strict CI installs can provision its native binary.

The rewrite is guarded: `scripts/minify-split-loader.ts` replaces a loader only when the minified output still exports the same `__wasm_split_load___<route>` initializers and still references the same `/pkg/monochange_app.js` import and `./chunk_N.wasm` / `./split___<route>.wasm` URLs. A minifier regression or an unexpected loader shape fails the build instead of reaching a deployment. esbuild is resolved from `MONOCHANGE_ESBUILD_BIN`, the workspace `node_modules/.bin/esbuild` devDependency, or `PATH`, in that order; the Docker builder installs a pinned esbuild binary (registry integrity digest verified) plus Node 24 so the identical script runs there.

<details>
<summary><strong>🔨 Refactor</strong></summary>

#### Cache the deployment image build between CI runs

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #905](https://github.com/monochange/monochange/pull/905)

The `Dockerfile` now resolves the leptoskit CLI pin in a separate `cli-pin` stage and copies only the resolved pin into the builder. Editing workspace crates no longer invalidates the CLI install layer; it rebuilds only when `[workspace.metadata.bin].leptoskit_cli` changes. The workspace sources are copied after the tool installs.

The `app-ci` `docker` job builds through Buildx with a GitHub Actions layer cache (`scope=app-image`) and restores the cargo registry and `app/target` cache mounts from the Actions cache, so a run recompiles only the crates that changed. The image contents, the smoke check, and the release-PR image export are unchanged.

#### Pin the navigation route-change collapse contract

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)

The navbar's route-change effect now shares one `close_menus` collapse core with the Escape handler, and the effect is created only in the browser build, like `color_mode`'s: reactive effects compile out of the server build, so the served markup and client behavior are unchanged while the collapse contract itself is unit-testable on the server. The web navigation verification journey now also opens the mobile panel on the homepage, follows a section link from that panel, and asserts the client-side route change collapses it (`aria-expanded` back to `false` and the panel removed from the accessibility tree).

The repository's JavaScript lint gate is warning-free again without weakening any rule: the deferred hydration loader keeps its bare function-expression contract (documented where the lint exception is declared), and the sequential polling, shutdown, and per-route benchmark loops keep per-site exceptions naming the ordering dependency each one protects.

</details>

<details>
<summary><strong>🧪 Testing</strong></summary>

#### Rehearse the SQLite release upgrade and the deployed backup mechanism

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #893](https://github.com/monochange/monochange/pull/893)

Release readiness for the website now rests on executed proofs instead of plans. A new rehearsal suite in `monochange_app_db` builds an authentic v0.3.3 database (the real first-five migration implementation, byte-identical to the `monochange_app/v0.3.3` tag, seeded from checked-in fixtures in `fixtures/tests/app-sqlite-release-upgrade/`), runs the current migration runner over it, and asserts every legacy row — including the opaque token bytes — survives unchanged, `_welds_migrations` records exactly the two candidate migrations (`006_create_oauth_state_uses`, `007_create_client_sessions`) while keeping the original five rows' ids and timestamps, `quick_check` and `foreign_key_check` stay clean, `users.session_epoch` defaults existing users to 0, and a second migration pass is idempotent without touching post-upgrade writes. A further test pins the rollback limit honestly: the v0.3.3 runner's migration list no-ops against the upgraded schema, which establishes reader/runner compatibility — not old-binary compatibility.

The deployed backup mechanism gets the same treatment: `scripts/sqlite-backup-rehearsal.ts` rehearses `harden-droplet.sh`'s `monochange-sqlite-backup` (`sqlite3 .backup` with a 14-day retention sweep) against the same schema fixtures. It proves a snapshot taken while committed rows sit in an uncheckpointed WAL contains them (a torn copy of just the database file misses those rows), that the snapshot restores into a different directory with clean `quick_check`, `integrity_check`, and `foreign_key_check`, that the source database is untouched, and that corrupt or missing snapshots are refused before any last-good destination is replaced.

`app/DEPLOY.md` and `app/deploy/digitalocean/OPERATIONS.md` now carry the concrete contract these proofs back: a data-preserving rollback checklist (back up before migrations, prefer image rollback, restore only deliberately after verifying the snapshot, preserve the Droplet's engine, bind mounts, secrets, and Caddy state, retain previous images and receipts), the honest limits (off-Droplet backups still unset, restores discard writes newer than the snapshot), and the rehearsal's evidence trail.

The rehearsal also confirms its owned SQLite writer has actually stopped before cleanup returns. A real stubborn-process regression covers forced termination and repeated cleanup; startup and operation failures share the same bounded teardown.

</details>

## 0.4.0

### 💥 Breaking Change

#### Upgrade the website to Leptos 0.9 with leptoskit_rpc

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #870](https://github.com/monochange/monochange/pull/870)

The nested `app/` workspace now links **Leptos 0.9.0-rc1** and **leptoskit / leptoskit_rpc 0.3**. Product RPCs register through `#[api]` on stable `/api/<endpoint>` paths, while cookie auth and Class B Axum mounts stay on hand-rolled routers.

Wire DTOs that used to live only under `monochange_app::server_fns::*` now define in `monochange_shared` and are re-exported from the old modules. Prefer the shared crate for new guests (extension / native); existing `server_fns` imports keep compiling through the re-exports, but public-api tooling treats the move as a major surface change.

```rust
// Prefer shared DTOs for new callers:
// Existing app code can keep:
use monochange_app::server_fns::auth::SessionUser;
use monochange_shared::OrganizationSummary;
use monochange_shared::SessionUser;
use monochange_shared::WebsiteRelease;
```

Form actions and server-fn clients must post to the stable endpoint path (no build-hash suffix):

```text
# before (Leptos 0.8 hashed server-fn URL)
POST /api/get_session/<build-hash>

# after (leptoskit_rpc #[api] + endpoint = "…")
POST /api/get_session
```

- **Leptos 0.9 stack** — Workspace `leptos`, `leptos_axum`, `leptos_meta`, `leptos_router`, and `server_fn` move to `0.9.0-rc1`. App `ssr` enables `leptoskit/server` + `leptoskit/rpc-ssr`; `hydrate` enables `leptoskit_rpc/web`.
- **`#[api]` on product RPCs** — All 31 product `#[server]` functions take `#[api(crate = "leptoskit_rpc", tag = "…")]` with `endpoint = "<name>"`.
- **Server / hydrate wiring** — `main` uses `leptoskit::server` re-exports; hydrate installs `any_spawner::Executor::init_wasm_bindgen` before `leptoskit_rpc::client::configure` (the live client spawns immediately), then `hydrate_lazy`. Class B routes still mount via `monochange_backend::machine_api_router`.
- **0.9 adaptation** — Rate-limit server-fn errors use `ServerFnError::ser()` response parts; OAuth fallback alias tests send `Host` so SSR path normalization matches `rate_limit::surface`.

### 🚀 Feature

#### Authenticate embedded feedback and approve connected-agent plans

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #860](https://github.com/monochange/monochange/pull/860)

Adds the project-scoped `/api/v1/feedback/{project}` API for backend-issued sessions, private draft conversations, suggestions, idempotent submissions, discussion, votes, worker pairing, leased jobs, and authenticated results. Register integrations in the feedback console, then exchange a backend credential at `POST /sessions` with the host-authenticated `user_id` and `surface` (`web` or `mobile`). Backend credentials are returned once; only digests persist. Rotating an integration expires its existing sessions.

Projects default to manual planning and can enable automatic planning for new eligible feature requests with a daily budget. Plans bind a material brief revision and pinned repository commit; only a maintainer can approve implementation. Connected workers receive scoped jobs and return changes for draft PRs. Existing direct GitHub build dispatch cannot bypass approval for projects using the new flow.

Set `OPENROUTER_API_KEY` and `MONOCHANGE_FEEDBACK_MODEL` to enable semantic suggestions and assistant replies. `MONOCHANGE_FEEDBACK_COMPLETIONS_URL` can select a deployment-owned compatible endpoint. Without a configured provider, or when it fails, keyword suggestions remain available and drafts are preserved. Existing project feedback documents load with empty integration and planning state; intake, quotas, idempotency, and jobs share the existing transactional save.

Fallback bug triage records suggested verification steps as unverified. Providing screen context alone no longer marks a bug as reproduced.

For hosts that only accept HTML, embed `/embed/feedback.html?organization=acme&project=web` with `allow-scripts allow-same-origin allow-popups allow-popups-to-escape-sandbox`. The hosted popup exchanges first-party monochange sign-in at `POST /api/feedback/iframe-session`, validates its Origin against `MONOCHANGE_GITHUB_CALLBACK_URL`, and issues a ten-minute feedback-only token. It shares the public portal identity and quotas, keeps tokens out of the parent and URLs, and requires no host secret. Deploy the generated frame HTML, CSS, and JavaScript alongside the API. Configure the host CSP `frame-src` for the deployment; preserve popup opener access and permit framing on the feedback page.

#### Start the leptoskit SSR layout with shared DTOs and Class B mounts

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #870](https://github.com/monochange/monochange/pull/870)

The website workspace gains the first leptoskit-shaped scaffolding without changing cookie auth or Class B machine HTTP contracts.

- **`app/leptoskit.toml`** — SSR on port 3000, `client_package = "monochange_app"`, route-split WASM bundles. Prefer `leptoskit serve` / `build` when the CLI is installed; `cargo leptos` remains the documented fallback.
- **`monochange_shared`** — Wire DTOs (`SessionUser`, repo/org/project summaries, installation status, book and website release types) for the WASM UI and future extension/native guests. Existing `server_fns` modules re-export them so imports stay stable.
- **`monochange_backend`** — `machine_api_router` mounts GitHub webhooks, hosted release OIDC, embed SDK, and CLI task routes via `monochange_app_api::api_router`.
- **Stable RPC paths** — Product `#[server]` functions set `endpoint = "<name>"` so leptoskit_rpc `#[api]` can pin routes after the Leptos 0.9 bump. Workspace deps declare `leptoskit` / `leptoskit_rpc` 0.3; the app still compiles on Leptos 0.8 until that upgrade lands.

#### Add leptoskit Android and iOS app scaffolds

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #868](https://github.com/monochange/monochange/pull/868)

`app/native/` now holds a leptoskit workspace for the monochange Android and iOS clients. Native screens share `monochange_rpc` types with the future web port and call `leptoskit_rpc` for the auth handshake (`SessionProbe` / `auth_handshake`) and project list (`ListProjects`). UI chrome follows the Release floor `--mc-*` tokens (mist page, ink, teal accent) instead of the legacy violet marketing palette.

Build the hosts with the leptoskit CLI after installing platform SDKs:

```bash
cd app/native
leptoskit doctor
leptoskit native prepare android   # needs ANDROID_HOME, SDK 36, NDK
leptoskit build --platform android
leptoskit native build ios-simulator   # macOS + Xcode only
```

Generated `.leptoskit/` trees stay local. Release signing still needs `LEPTOSKIT_ANDROID_*` keystore secrets on Android and an Apple development team on iOS; this scaffold does not ship store credentials.

### 🐛 Fixed

- **Reboot the production Droplet after security updates.** The DigitalOcean hardening script now writes `/etc/apt/apt.conf.d/51unattended-upgrades-auto-reboot`, so the Droplet reboots at 07:30 UTC when an unattended Ubuntu security upgrade leaves `/var/run/reboot-required`. The new kernel is activated instead of waiting for a manual reboot; Compose restarts the app and Caddy because both use `restart: unless-stopped`. The operations guide documents the window, the short outage, and the Docker repository updates that still need a manual pass. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #856](https://github.com/monochange/monochange/pull/856)

#### Integrate feedback with copyable installation examples

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #864](https://github.com/monochange/monochange/pull/864)

The installation guide now distinguishes a paste-only iframe using monochange sign-in from SDK and script integrations using a host-authenticated backend. It includes package installation commands, a complete backend token-handler example, a plain HTML script example, Flutter token conversion, and an end-to-end verification checklist.

Coding agents can follow `docs/agents/feedback-widget.md` from `AGENTS.md` to locate the implementation and run focused local checks. The guide distinguishes project slugs from numeric IDs and makes publication and deployment prerequisites explicit. Runtime behavior is unchanged; the patch note covers the rendered website documentation.

#### Add canonical `monochange format` command

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #854](https://github.com/monochange/monochange/pull/854)

Adds `monochange format` to rewrite `monochange.toml` in the idiomatic layout: top-level sections in a fixed order, `[package.*]` and `[group.*]` tables sorted by id, group members sorted alphabetically, and `[cli.*]` workflows last. Comments stay attached to their tables and the document header stays at the top.

The command formats the result with taplo using the repository's tab-based, 100-column configuration, so it does not require a separate taplo installation. Use `monochange format --check` to fail CI when the file needs formatting without writing changes. The repository's `lint:monochange` task and CI lint job now run that check.

#### Encrypt GitHub OAuth tokens at rest and scope the hosted API token

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #834](https://github.com/monochange/monochange/pull/834)

Two changes to the monochange.dev database and hosted API:

- GitHub user access and refresh tokens are now sealed with AES-256-GCM before they are written to the SQLite database, under a new required `TOKEN_ENCRYPTION_KEY` secret (`auth` section for production, generated in development and CI). A database file disclosure no longer leaks live GitHub tokens. Rows written before this change stay readable in plaintext and are replaced with sealed values the next time the token refreshes; rotating the key invalidates stored tokens and users simply sign in again.
- The deployment-wide `MONOCHANGE_TOKEN` no longer authorizes every connected repository. It only acts on repositories listed in the new `MONOCHANGE_TOKEN_REPOSITORIES` environment variable (`owner/repo`, comma or whitespace separated, case-insensitive). Deployments that rely on the token must list the repositories it may act on, or use GitHub Actions OIDC tokens, which were already restricted per repository.

#### Tighten hosted endpoint verification and startup secret checks

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #833](https://github.com/monochange/monochange/pull/833)

The hosted release API now rejects three edge cases that previously slipped through verification:

- GitHub Actions OIDC tokens must be signed with RS256. The verifier pinned the algorithm to the token header before, so a token that named any other algorithm selected how its own signature was checked.
- The server refuses to start when the resolved `JWT_SECRET` is an empty string. An empty secret is a valid HMAC key, and a profile that resolves the secret to nothing would have signed session tokens anyone could forge.
- The unreachable "repository mismatch" check after the connected-repository lookup is gone. Repositories are resolved by exact full name, so the check could never fire.

The constant-time comparison used for `MONOCHANGE_TOKEN` checks is now shared with the webhook signature path instead of existing as two identical copies.

#### Create hosted release trees with inline file contents

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #861](https://github.com/monochange/monochange/pull/861)

When a workflow sends release file contents instead of a prebuilt tree, `POST /api/release-commits` now creates the tree in one GitHub request with the contents inline. Previously the app made one installation-token `POST /git/blobs` request per file. Releases touching more than about 80 files hit GitHub's secondary rate limit for content creation, and the request outlasted the CLI's timeout. That broke the fallback the CLI uses when its own token cannot build the tree.

Deletions are still sent as `"sha": null`. A release with more than 4 MiB of file contents is split into tree requests chained through `base_tree`. A request that lists no files still creates a tree on the base commit, as before.

#### Protect hosted release branches and pull requests

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #852](https://github.com/monochange/monochange/pull/852)

Enforce hosted release authorization before creating or moving any branch. Every hosted commit must name a `<prefix>/release` branch distinct from both the requested base and the repository default. Older clients may still create or fast-forward a valid release branch without naming a base; replacing an existing release branch requires a named base whose head still matches the prepared commit.

Hosted pull request updates now require a server-signed marker bound to the PR number, node ID, bot creator, repository IDs, head, and base. Requests cannot adopt an unrelated PR or enable auto-merge on it. Existing release PRs without a marker must be closed and recreated once; rotating the deployment JWT signing secret also requires recreating open release PRs. If GitHub creates a release PR but its marker update fails, close the newly created PR identified in the error before retrying.

- **Preserve workflows in hosted release commits.** Hosted release commits now compare the final `.github/workflows` subtree with the prepared base for both uploaded files and prebuilt trees. Requests fail if workflow contents change, a protected directory becomes a file, or a tree listing is incomplete. Uploaded file paths must be canonical repository-relative paths and cannot replace or delete `.github` or `.github/workflows`; uploads to other `.github` files remain supported. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #849](https://github.com/monochange/monochange/pull/849)
- **Enforce leptoskit component lint rules in CI.** Website UI crates now run the official `leptoskit lint` rules (`component_attribute`, `markup_style` with `markup = "view"`) through `lint:leptoskit`, which is wired into `lint:all`, `lint:push`, and the CI lint job. Maintainers install `leptoskit_cli` via `cargo bin --install` (pinned in `[workspace.metadata.bin]`) and run `devenv shell lint:leptoskit` locally; each `leptoskit.toml` should deny those rules so `#[component]`, `view!` markup, and PascalCase component names stay required. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #871](https://github.com/monochange/monochange/pull/871)

#### Bound OAuth work and reject callback replays

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #847](https://github.com/monochange/monochange/pull/847)

`/login` and `/auth/callback` now consume the anonymous address bucket before server rendering. Valid signed callback state is atomically consumed in SQLite before the provider exchange, so replaying the original cookie cannot trigger more exchanges, including after a process restart. Failed exchanges also consume their state; start a fresh sign-in attempt to retry.

The application runs migration `006_create_oauth_state_uses` on startup. Consumed states are retained until their signed expiry and pruned during subsequent callbacks. Provider token requests have a ten-second timeout, and each app process permits at most sixteen concurrent exchanges. Saturated requests can retry their existing state because capacity rejection happens before consumption. Existing rate-limit environment variables continue to control the address bucket.

#### Bound OIDC signing key refreshes independently of token key IDs

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #848](https://github.com/monochange/monochange/pull/848)

Authentication for `POST /api/release-commits` and `POST /api/release-requests` now rejects unknown signing key IDs from a fresh JWKS cache without contacting GitHub. The cache remains valid for ten minutes. Concurrent refreshes share one request, and a shared retry deadline of thirty seconds prevents failed or cancelled attempts from restarting once per key ID. Invalid tokens can no longer force one provider request per attempt.

A signing key first published by GitHub while the cache is fresh is not fetched or accepted until that ten-minute cache expires.

JWKS responses must have a successful HTTP status and fit within 64 KiB before parsing. Failed refreshes retain the previous key set but do not authorize tokens with expired keys. Deployments and workflow callers need no configuration changes.

#### Authorize organization access through stable provider identities

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #846](https://github.com/monochange/monochange/pull/846)

Bind dashboard organization and project authorization to each installation's stable provider account ID. GitHub membership responses must identify that same account before granting repository access, and legacy installations resolve their identity before membership checks. Organization logins remain display metadata; duplicate stored logins cannot select a tenant through public project routes. No configuration or data migration is required.

#### Patch pulldown-cmark exponential parsing advisory

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #865](https://github.com/monochange/monochange/pull/865)

Bump `pulldown-cmark` from 0.13.4 to 0.13.6 in `app/Cargo.lock`.

0.13.4 grows its event stream exponentially when `ENABLE_WIKILINKS` is set, so a crafted markdown document pins a CPU for the duration of the parse (RUSTSEC-2026-0414, RUSTSEC-2026-0433). Patch-level move inside the existing 0.13 requirement; no source changes.

- **Clarify release-record validation in the CLI guide.** The `CommitRelease` reference now keeps mismatch protection enabled in its formatting example. It explains which prepared fields are checked, how rejected records preserve neighboring release records, and when deliberate recovery with `update_release_json = true` is appropriate. Whitespace and JSON key ordering require no configuration change. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #850](https://github.com/monochange/monochange/pull/850)

<details>
<summary><strong>🔒 Security</strong></summary>

#### Mitigate CVE-2026-98432 on the production Droplet

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #859](https://github.com/monochange/monochange/pull/859)

The DigitalOcean deployment now installs a persistent nftables prerouting rule that drops inbound IPv4 TCP packets carrying IP options. The vulnerable kernel path is only reachable from a connection request with IP options, and the prerouting hook covers both host services and Docker-published Caddy ports.

Ubuntu 24.04 has not released a fixed kernel yet. The rule stays until the Droplet runs a kernel that includes the upstream fix, then `mitigate-cve-2026-98432.sh --remove` removes the table, unit, and helper files. Caddy also runs with `GODEBUG=multipathtcp=0` so its Go listener does not negotiate MPTCP, which the demonstrated exploit requires; the underlying bug is not MPTCP-specific, so the kernel update remains the real fix.

</details>

## 0.3.3

### 🐛 Fixed

#### Read GitHub OAuth token replies without discarding the error

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #828](https://github.com/monochange/monochange/pull/828)

`exchange_code` and the user-token refresh in `github_user_access_token` no longer call `reqwest::Response::json` on `POST /login/oauth/access_token`. They read the body as text and parse it in `parse_token_response`, which:

- returns `GitHub rejected the sign-in: <error_description> (<error>)` when GitHub sends an OAuth error instead of a token;
- accepts `application/x-www-form-urlencoded` replies and lifetimes sent as strings (`"expires_in": "28800"`);
- reports any other body as `GitHub returned an unreadable token response (HTTP <status>, <content type>): <title or first 200 characters>` and logs it with `tracing::warn!`.

Refresh failures still ask the user to sign in again, but the server log now carries GitHub's reason.

- **Document native package release setup.** The hosted ecosystem guide now explains how to configure Swift, CocoaPods, and Gradle packages, including versioned files and registry credentials. Follow the native ecosystem sections when adding Apple or Android packages to an existing workspace; Gradle and CocoaPods publishing require `trusted_publishing = false` and their registry credentials. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #830](https://github.com/monochange/monochange/pull/830)

## 0.3.2

### 🚀 Feature

- **Commit release trees built by the workflow.** `POST /api/release-commits` accepts a `tree` instead of `files`. The server checks that the request names exactly one of them and that `tree` is a git object id, then creates the release commit on that tree without uploading any blobs. A tree whose `.github/workflows` differs from the base commit's is refused with `422 Unprocessable Entity` before anything is written, keeping the rule that the bot never changes GitHub workflows. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #812](https://github.com/monochange/monochange/pull/812)

#### Report installations that haven't approved the app's new permissions

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #819](https://github.com/monochange/monochange/pull/819)

GitHub keeps each GitHub App installation on the permissions it approved until an owner of the account accepts the app's newer request. The new `permission_updates` server function compares the app registration's permissions (`GET /app`) with each of the signed-in user's installations (`GET /app/installations/{id}`) and returns the accounts that are behind, the missing permissions, and the GitHub settings page where an owner reviews the request. The dashboard shows them in a notice above the repository connection panel.

`monochange_app_api::github_app` gains `GitHubAppAuth::requested_permissions`, `GitHubAppAuth::installation_permissions`, and `pending_permissions`, which lists permissions the app requests above the installation's level:

```rust
let requested = app.requested_permissions(&http).await?;
let granted = app.installation_permissions(&http, installation_id).await?;
let missing = monochange_app_api::github_app::pending_permissions(&requested, &granted);
```

A failed GitHub lookup leaves that account out of the list instead of failing the dashboard. No configuration changes are needed.

### 🐛 Fixed

- **Send a User-Agent when the app calls the GitHub API.** Hosted release commits failed with `502` and "failed to mint installation token" because `POST /app/installations/{id}/access_tokens` went out without a `User-Agent` header, which GitHub rejects with `403 Forbidden`. The shared `reqwest::Client` built in `AppState::new` now sets `User-Agent: monochange`, so installation token, tree, commit, ref and pull request calls all identify the app. No configuration change is needed; redeploy monochange.dev to pick it up. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #818](https://github.com/monochange/monochange/pull/818)

#### Document how command output is ordered

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #813](https://github.com/monochange/monochange/pull/813)

The progress output reference now explains the order every multi-line command follows: the plan, its details, the log, the detailed results, and a closing summary line. It includes a placeholder publish example and lists the new `publish_plan` JSON progress event.

The `PublishPackages` and `PlaceholderPublish` step references now say that results end with their summary line, and describe how a registry rate limit is reported and resumed.

#### Check hosted release credentials before reading the request body

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #810](https://github.com/monochange/monochange/pull/810)

`POST /api/release-commits` and `POST /api/release-requests` now verify the `Authorization` bearer token (GitHub Actions OIDC or `MONOCHANGE_TOKEN`) before reading the request body. A caller without valid credentials gets `401` without the server buffering its payload. Previously the JSON body, up to 32 MiB for release commits, was read and parsed before authentication.

The release commit body limit drops from 32 MiB to 8 MiB, which still fits monochange's own grouped release (about 3 MiB). A body over the limit now returns `413 Payload Too Large` instead of `400`, and the release request endpoint keeps a 2 MiB limit. An OIDC token for one repository still gets `403` when the request targets another, now before the repository lookup.

`AppState` gains `oidc: Arc<OidcVerifier>`, so the GitHub Actions JWKS is cached across requests instead of being fetched on every call.

- **Recommend `monochange publish` commands in the docs.** The guides, CLI step reference, and readme now use `monochange publish packages`, `monochange publish readiness`, and `monochange publish placeholder` in examples and instructions, and say that the matching `monochange step` commands remain supported for compatibility. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #811](https://github.com/monochange/monochange/pull/811)

## 0.3.1

### 🚀 Feature

#### Rate limit the API per client

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #807](https://github.com/monochange/monochange/pull/807)

The new `monochange_app::rate_limit` module limits Leptos server functions and the REST endpoints under `/api` with [`governor`](https://docs.rs/governor) GCRA buckets. Requests with a valid session cookie count against the signed-in user's bucket (300 a minute, burst 100); every other request counts against its client address (60 a minute, burst 30), with IPv6 addresses grouped by their /64. Pages, `/pkg` assets, `/health`, and `/api/github/webhooks` are not limited.

`X-Forwarded-For` is read from the right and only when the peer is a loopback or private address, which is Caddy in the production deployment. The server now runs with `into_make_service_with_connect_info::<SocketAddr>()` so the middleware sees the peer address.

Limited responses carry `RateLimit-Policy` and `RateLimit` fields, and a `429 Too Many Requests` adds `Retry-After`. Server function rejections use the `ServerFnError` encoding (`ServerError|Too many requests. Try again in 12 seconds.`); REST rejections use the endpoints' `{"message": ...}` JSON body.

Override the limits with environment variables; a value that isn't a whole number above zero stops startup:

```bash
MONOCHANGE_RATE_LIMIT_ANONYMOUS_PER_MINUTE=60
MONOCHANGE_RATE_LIMIT_ANONYMOUS_BURST=30
MONOCHANGE_RATE_LIMIT_AUTHENTICATED_PER_MINUTE=300
MONOCHANGE_RATE_LIMIT_AUTHENTICATED_BURST=100
```

#### Filter and paginate repository lists

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #804](https://github.com/monochange/monochange/pull/804)

The new `monochange_app::repository_filter` module holds the dashboard's list rules: `RepositoryFilter` reads the `q` (name search) and `org` (account) query keys and builds links with `href`, `matches_search` matches a repository's name (or `owner/name` when the search contains `/`), and `repository_page` returns one `REPOSITORIES_PER_PAGE` (20) page with its position and page count.

The new `components::repository_list` module renders them: `RepositoryFilters` (a GET search form that updates the URL in place after hydration), `RepositoryPager` (one list's pages), and `RepositoryPicker` (project-form checkboxes with a name filter that only hides rows, so hidden selections still submit). `RepoInfo` now derives `PartialEq` and `Eq`.

```text
/dashboard?q=web&org=acme
```

### 🐛 Fixed

#### Accept hosted release commits larger than 2 MiB

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #803](https://github.com/monochange/monochange/pull/803)

`POST /api/release-commits` now accepts request bodies up to 32 MiB (`monochange_app_api::RELEASE_COMMIT_BODY_LIMIT`). Before this change, the route used axum's 2 MiB default, so a grouped release that rewrote many changelogs was rejected with `400 Bad Request` (`length limit exceeded`) before it was authenticated. monochange's own release commits already send about 3 MiB of changelog content.

Other API routes keep the 2 MiB default. No configuration change is needed; deploy the new app version before switching a large repository's release workflow to `commit_backend = "hosted"`.

- **Document pnpm trusted publishing.** The trusted-publishing and configuration guides now explain that pnpm workspaces publish with `pnpm publish`, including under trusted publishing, that this requires pnpm 11.1.3 or later on the publishing runner, and why monochange passes `--no-git-checks` to pnpm. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #809](https://github.com/monochange/monochange/pull/809)

## 0.3.0

### 💥 Breaking Change

#### Require GitHub sign-in to write on the feedback portal

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #798](https://github.com/monochange/monochange/pull/798)

**Breaking change:** `server_fns::auth::get_login_url` now takes `next: Option<String>`, and `server_fns::portal::VIEWER_COOKIE` is removed along with the `__Host-monochange_viewer` cookie. Callers pass `None` to keep the old behavior:

```rust
// before
let url = get_login_url().await?;

// after
let url = get_login_url(None).await?;
```

`share_feedback`, `portal_vote`, and `portal_reply` now refuse a visitor without a valid session ("Sign in with GitHub to share.", "… to vote.", "… to join the discussion."). `portal_view` stays public: a missing, expired, or forged session reads as signed out, and `PortalSnapshot` gains `viewer: Option<PortalViewer>` with the visitor's login and avatar.

A signed-in visitor's per-project id comes from the new `monochange_app_api::feedback::account_viewer_id(secret, provider, external_id, project_id)`, an HMAC of `"{provider}:{external_id}"`. One account votes once per project, ids can't be linked across projects, and stored feedback never names a GitHub login. Items shared under a cookie id keep their votes and stay listed, but their author no longer sees them under "Yours".

Sign-in can return to where it started. `get_login_url(next: Option<String>)` and `oauth::login_state_returning(secret, next)` sign the destination into the OAuth state cookie, `VerifiedOAuth::return_to` carries it back, and `exchange_code` redirects there instead of `/dashboard`. `oauth::return_path` accepts only same-site paths, so absolute, protocol-relative, and backslashed values, control characters, and paths over 512 bytes fall back to the dashboard:

```text
/login?next=%2Fp%2Facme%2Fpocketbook%23roadmap  → back to /p/acme/pocketbook#roadmap
/login?next=%2F%2Fevil.example                  → /dashboard
```

#### Remove the placeholder roadmap and feedback server functions

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #786](https://github.com/monochange/monochange/pull/786)

**Breaking change:** the placeholder server functions that predate project feedback are removed from `monochange_app`, along with their HTTP endpoints:

- `server_fns::roadmap::list_roadmap`, `server_fns::roadmap::vote_roadmap_item`, and `server_fns::roadmap::RoadmapItem` (the whole `server_fns::roadmap` module);
- `server_fns::feedback::submit_feedback` and `server_fns::feedback::FeedbackSubmission`.

They returned empty results and nothing called them. Use the project feedback server functions instead: `portal_view`, `share_feedback`, and `portal_vote` in `server_fns::portal` for the public portal, and `feedback_console`, `feedback_action`, and `maintainer_reply` in `server_fns::feedback` for maintainers.

```rust
// before
let items = server_fns::roadmap::list_roadmap(repo_id).await?;

// after
let snapshot = server_fns::portal::portal_view(organization, project).await?;
let roadmap = snapshot.map(|snapshot| snapshot.feed.roadmap);
```

No migration guide applies: these functions were only reachable from the website's own pages, which the same release replaces.

#### Share accepted feedback as screened contributor tasks

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #801](https://github.com/monochange/monochange/pull/801)

Projects can opt into the experimental shared compute flow and share an accepted item as a task that contributors run with their own agents. The new `monochange_app_feedback::tasks` module holds the task model (`TaskDraft`, `TaskTarget`, `ContributorTask`, `PublicTask`, `TaskStatus`) and `screen_task`, the rules that run before a task lists. `FeedbackService` gains `set_shared_compute`, `task_repository`, `share_task`, `withdraw_task`, `open_tasks`, and `open_task`, and `FeedbackState` stores `shared_compute` and `tasks` (both default when an older document loads).

`monochange_app_api::feedback::share_task` pins a task to the tip of the issue repository's default branch through the new `github_app::default_branch_head`, and lists it for `TASK_LIFETIME` (14 days). Anyone can read open tasks without signing in:

```sh
curl https://monochange.dev/api/projects/acme/invoices/tasks
curl https://monochange.dev/api/projects/acme/invoices/tasks/task-1
```

The console calls the new `set_shared_compute`, `share_task`, and `withdraw_task` server functions.

**Breaking change:** `ConsoleView` gains `shared_compute`, and `ConsoleItem` gains `tasks` and `shareable`, so code that builds them with struct literals must set the new fields:

```rust
ConsoleItem {
	// ...existing fields
	tasks: Vec::new(),
	shareable: false,
}
```

#### Replace page components with lazy route types

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #796](https://github.com/monochange/monochange/pull/796)

The public page components (`BookPageView`, `ChangelogPage`, `DashboardPage`, `FeedbackConsolePage`, `InstallPage`, `OrganizationPage`, `PortalPage`, `PricingPage`, `ProjectPage`, and the private `AuthCallbackPage`) are gone. Each route is now a `LazyRoute` implementation (`BookRoute`, `ChangelogRoute`, `DashboardRoute`, `FeedbackConsoleRoute`, `InstallRoute`, `OrganizationRoute`, `PortalRoute`, `PricingRoute`, `ProjectRoute`, `AuthCallbackRoute`) whose `data()` creates the route's resources and whose `view()` renders them, referenced from `app.rs` through `Lazy::<Route>::new()`. Nothing outside this crate consumed the components; the website's rendered output is unchanged.

```rust
// Before
<Route path=path!("/dashboard") view=DashboardPage />

// After
#[lazy_route]
impl LazyRoute for DashboardRoute {
	fn data() -> Self { /* resources */ }
	fn view(this: Self) -> AnyView { /* renders this */ }
}

<Route path=path!("/dashboard") view={Lazy::<DashboardRoute>::new()} />
```

### 🚀 Feature

#### Build accepted feedback with the repository's agent

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #798](https://github.com/monochange/monochange/pull/798)

The maintainer console offers `ConsoleAction::BuildWithAgent` (`"build_with_agent"`) on accepted items whose GitHub issue names its repository. `monochange_app_api::feedback::start_agent_build(state, scope, item_id)` checks that the issue's repository has `AGENT_WORKFLOW` (`.github/workflows/monochange-feedback-build.yml`), sends it a `repository_dispatch` event named `AGENT_BUILD_EVENT` (`monochange-feedback-build`), and moves the item to building. A missing workflow returns the new `FeedbackError::AgentWorkflowMissing`, and a failed dispatch leaves the item accepted so it can be retried.

The event's `client_payload` is the new `monochange_app_feedback::BuildRequest`, ids only:

```json
{
	"item": "fb-12",
	"repository": "acme/web",
	"issue_number": 42,
	"branch": "fix/feedback-fb-12"
}
```

`github_app::repository_file_exists` and `github_app::dispatch_repository_event` are the new GitHub calls behind it; both use the Contents access hosted releases already need. The repository's workflow, which runs the agent with a read-only token and opens a draft pull request with the `Feedback-Item:` trailer from a separate job, is documented in the new "Build accepted feedback with an agent" guide.

#### Advance project feedback from pull request and release webhooks

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #788](https://github.com/monochange/monochange/pull/788)

`POST /api/github/webhooks` now handles `pull_request` and `release` events for every project that includes the event's repository:

| Event                                            | Effect                                                                                                                                                                                                                                          |
| ------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `pull_request` `opened`, `reopened`, or `edited` | `FeedbackService::observe_pull_request` moves accepted or building items to review when the body closes their issue in the same repository (`Fixes #12`, `Fixes owner/name#12`, or an issue URL) or names them with a `Feedback-Item:` trailer. |
| `pull_request` `closed` with `merged: true`      | Calls `observe_merge`.                                                                                                                                                                                                                          |
| `release` `published` (not prereleases)          | Calls `ship_merged`. The version is the tag without a path prefix or leading `v` (`web/v1.2.0` → `1.2.0`); the notes link is the release page.                                                                                                  |

New public API:

- `monochange_app_feedback::closing_issue_numbers` and `feedback_trailers` parse pull request bodies.
- `IssueRef::is_in` checks an issue's repository.
- `monochange_app_api::feedback::Delivery` and `observe_delivery` apply an event to each affected project.

`monochange_app_api::feedback::update` no longer saves when an operation leaves the state unchanged and produces no notifications, so unrelated webhook traffic doesn't bump document versions.

Existing GitHub App registrations must subscribe to the `release` event. No new permission is required.

#### Use GitHub App user authorization for repository onboarding

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #782](https://github.com/monochange/monochange/pull/782)

Configure the GitHub App callback as `https://monochange.dev/auth/callback` and store its client ID and client secret in the `monochange_app` production profile. Login now uses PKCE and an exact callback URI, installation state is bound to the initiating browser, and expiring GitHub user tokens are refreshed from credentials stored by the new database migration.

#### Store organisations and projects for connected repositories

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #785](https://github.com/monochange/monochange/pull/785)

Database migration `004_add_organizations_and_projects` adds `provider` to `users`, `organizations`, `installations`, and `repositories`, adds `installations.organization_id` and `organizations.account_type`, and creates `projects` and `project_repositories`. Project repositories are keyed by `(provider, repository_external_id)` instead of `repositories.id`, so projects survive an uninstall and reinstall. Rolling the migration back leaves `installations.organization_id` in place because SQLite cannot drop a foreign-key column.

`installation` and `installation_repositories` webhooks now upsert the installation's account into `organizations` through `monochange_app_db::projects::link_installation_organization`. Installations recorded earlier are linked on first visit through the new `GitHubAppAuth::installation_account`, which reads `GET /app/installations/{id}` with the app JWT.

New server functions in `monochange_app::server_fns::organizations` (`list_organizations`, `organization_overview`, `create_project`, `project_overview`, `update_project`, `delete_project`) derive access from the repositories a user can manage, reusing the existing organisation-owner check. Routes `/dashboard/{organization}` and `/dashboard/{organization}/projects/{project}` render them; project forms use plain `ActionForm` fields such as `repositories[]`, so they work before hydration.

#### Store project feedback and expose the console and portal

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #786](https://github.com/monochange/monochange/pull/786)

Adds the `monochange_app_feedback` crate: the feedback pipeline with intake validation, prompt-injection screening, a `TriageEngine` seam with `RuleBasedTriage`, discussion and re-triage, voting, maintainer-only decisions, duplicate folding, and notifications. It also includes the disclosure rules (`Sensitivity::allowed_on(Surface, RepositoryVisibility)`) and the GitHub handoff drafts. `FeedbackService::from_state` and `state` round-trip a project's `FeedbackState`. Issue and pull request references now carry their repository, so merges and releases match by repository as well as number (`observe_merge(repository, number)` and `ship_merged`).

Database migration `005_create_project_feedback` adds `project_feedback`, one versioned JSON document per project, and `feedback_notifications`. `monochange_app_db::feedback::save_feedback` uses optimistic concurrency, and `monochange_app_api::feedback::update` reruns an operation on a lost race, up to three attempts. `monochange_app_api::feedback::create_issue` opens an issue through the GitHub App installation token with the new `github_app::create_issue`, then links it.

New server functions: `feedback_console`, `feedback_action`, and `maintainer_reply` for maintainers, plus `portal_view`, `share_feedback`, `portal_vote`, `portal_reply`, `similar_requests`, and `preview_markdown` for the public portal. Visitors are identified by a random `__Host-monochange_viewer` cookie, mapped to a per-project pseudonymous id with `feedback::viewer_id`. A project with a private or disconnected repository is treated as private.

#### Split the website client, compress the edge, and gate page performance

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #796](https://github.com/monochange/monochange/pull/796)

Release builds must now pass `cargo leptos build --release --split` (the Dockerfile and app CI do): every route except the landing and login views is a `#[lazy_route]` boundary, so the initial WASM download excludes dashboard, organisation, project, feedback, portal, book, changelog, install, and pricing code. Server functions referenced only by those views move into their route chunks, and the client hydrates through `leptos::mount::hydrate_lazy`, which lazy routes require.

Build and deployment changes:

- The WASM client compiles with the new `wasm-release` profile (`opt-level = "z"`, `panic = "abort"`, js-minify enabled) while the server binary stays on a runtime-first `release` profile (`opt-level = 3`).
- `strip` moved from the cargo profile into the Dockerfile: cargo's implicit `-C strip=debuginfo` corrupts proc-macro dylibs on newer macOS hosts, so profiles set `strip = "none"` and the image strips the server binary after linking. Proc-macros and build scripts build at `opt-level = 0` via `build-override`, which also speeds up cold builds.
- The Dockerfile uses BuildKit cache mounts for the cargo registry and target directory, so dependency artifacts survive between image builds.
- `/pkg` hydration assets are served `Cache-Control: public, max-age=0, must-revalidate` and the static file handler answers `If-Modified-Since` with 304s, so a deployment can never pair fresh HTML with stale client code while repeat visits revalidate for free. The image ships precompressed `.gz`/`.br` siblings of every pkg asset that the file handler serves to accepting clients, and the Caddy edge enables `encode zstd gzip` for everything else — production previously shipped every byte uncompressed.
- `app/deploy/verify-image.sh` also asserts the split build's manifest and that pkg assets are served gzip-compressed to accepting clients.

New website benchmarking, run by the `benchmark` job in `app-ci.yml` on every app-affecting change and locally through `pnpm bench:website` / `pnpm size:website`:

- `scripts/benchmark-website.ts` boots the release server against a throwaway SQLite database and runs Lighthouse (desktop preset) across the core flows, failing when metrics in `scripts/website-budgets.json` regress. `MONOCHANGE_ALLOW_BENCHMARK_BUDGET_FAILURES=true` keeps the CLI benchmark escape hatch.
- `scripts/website-size.ts` compares the gzip transfer size of `app/target/site/pkg` against the committed `scripts/website-size-baseline.json` and fails when the total grows beyond 1% (or a transferred file beyond 5%, absorbing cross-platform codegen variance) until the baseline is deliberately updated with `pnpm size:website:update`.

### 🐛 Fixed

- **Document the `--color` flag in the progress output reference.** The progress output reference page on the website now has a "Color" section that explains the global `--color <auto|always|never>` flag and the order in which `NO_COLOR`, `CLICOLOR_FORCE`, `CLICOLOR`, and `TERM=dumb` are checked under `auto`. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #795](https://github.com/monochange/monochange/pull/795)
- **Document the production GitHub App configuration.** The deployment guide now records the GitHub App permissions, webhook events, OAuth boundary, installation flow and production secret locations required to connect repositories and create commits safely. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #777](https://github.com/monochange/monochange/pull/777)

#### Warn at startup when the GitHub App is not configured

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #799](https://github.com/monochange/monochange/pull/799)

The app now logs a warning at startup when `GITHUB_APP_ID`, `GITHUB_APP_PRIVATE_KEY`, and `GITHUB_APP_WEBHOOK_SECRET` are all unset. Before this change, a deployment without these values started silently and the dashboard only reported "Repository connection is unavailable", so operators had no server-side signal pointing at the missing credentials.

Configuration is unchanged. To enable repository connection in production, add the three values as fields of the `github` section in the `monochange.dev` item of the `monochange` vault and restart the app:

```bash
docker compose restart app
docker compose logs --tail=100 app
```

- **Explain which issues `CommentReleasedIssues` links.** The `CommentReleasedIssues` reference page now has a "Which issues are linked" section. It explains that only numbers GitHub resolves to issues in the release repository are linked, that pull requests, other repositories and code are skipped, and what happens when the lookup fails. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #797](https://github.com/monochange/monochange/pull/797) · _Closed issues:_ [#745](https://github.com/monochange/monochange/issues/745)

#### Resolve the hosted release API token through Monosecret

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #789](https://github.com/monochange/monochange/pull/789)

The hosted release endpoints (`POST /api/release-commits` and `POST /api/release-requests`) read `MONOCHANGE_TOKEN` straight from the process environment. It was the only release secret that bypassed the app's secret manifest, so production never supplied it from 1Password.

`MONOCHANGE_TOKEN` is now an optional password entry in `app/monosecret.toml`. The production profile reads it from the `release` section of the `monochange.dev` item, and it is loaded into `AppState::api_token`; an empty value counts as unset. Behavior is unchanged: tokens are compared in constant time, an unconfigured token answers `503`, and a wrong token answers `401`.

Operators who set `MONOCHANGE_TOKEN` as a plain environment variable on the server must add it as a `MONOCHANGE_TOKEN` password field in the `release` section of the `monochange.dev` item instead. Deployments that rely only on GitHub Actions OIDC need no change.

#### Refresh existing release branches from hosted release commits

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #789](https://github.com/monochange/monochange/pull/789)

`POST /api/release-commits` returned `409 Conflict` whenever the release branch existed at any commit other than the run's base commit. After the first run the branch always holds the previous release commit, so every later push failed until the release pull request was merged and its branch deleted.

The release branch is rebuilt from the base branch on every run, so the endpoint now replaces it with a forced ref update. Creating the branch or fast-forwarding it from `base_commit` is always allowed. A forced replacement is allowed only when all of these hold:

- the request names `base_branch` (CLIs before this release do not);
- the branch has the release-branch shape `<branch_prefix>/release`;
- the branch is neither `base_branch` nor the repository's default branch (read from `GET /repos/{owner}/{repo}` only when a force is needed);
- `base_branch` still points at `base_commit`.

When the base branch has moved, the run is stale and the endpoint returns `409` with a `base branch ... moved` message, leaving the release to the run for the newer commit. Any other refused replacement returns `409` with a `release branch ... moved` message, so a caller cannot force `main` or another non-release branch onto a different commit. The branch check runs before any blob, tree, or commit is written.

Both hosted endpoints now reject branch names that are not plausible Git refs with `400`: empty names, `..`, `//`, `@{`, a leading `/` or `-`, a trailing `/`, `.`, or `.lock`, control characters, and characters that Git forbids or that would change the API URL (`space ~ ^ : ? * [ \ # %`).

The endpoint also reported `verified: true` for every commit; it now returns GitHub's verification result.

- **Refresh shared ecosystem docs for Yarn lockfile support.** The shared documentation blocks on the website's guide pages and readme consumers now list Yarn workspaces and lockfiles alongside npm, pnpm, and Bun. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #778](https://github.com/monochange/monochange/pull/778) · _Closed issues:_ [#772](https://github.com/monochange/monochange/issues/772)

<details>
<summary><strong>🔨 Refactor</strong></summary>

#### Load monochange.dev secrets through Monosecret from one 1Password item

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #791](https://github.com/monochange/monochange/pull/791)

Production startup now reads every credential from a single 1Password item with one batched read, instead of one SecretSpec item per secret. This keeps the app well under the 1Password service-account request quota. Before deploying this release, operators must copy the production values into the new item and install the new Compose file.

`app/secretspec.toml` is replaced by `app/monosecret.toml`. The container selects its profile with `MONOSECRET_PROFILE` and no longer sets a provider:

```yaml
# before
environment:
  SECRETSPEC_PROFILE: production
  SECRETSPEC_PROVIDER: onepassword://monochange

# after
environment:
  MONOSECRET_PROFILE: production
```

The production profile reads the `monochange.dev` item in the `monochange` vault. Each secret is a field labelled with its name, in a section named after its group:

| Section   | Fields                                                                                                             |
| --------- | ------------------------------------------------------------------------------------------------------------------ |
| `auth`    | `JWT_SECRET`                                                                                                       |
| `github`  | `GITHUB_CLIENT_ID`, `GITHUB_CLIENT_SECRET`, `GITHUB_APP_ID`, `GITHUB_APP_PRIVATE_KEY`, `GITHUB_APP_WEBHOOK_SECRET` |
| `release` | `MONOCHANGE_OIDC_AUDIENCE` (optional)                                                                              |
| `ai`      | `OPENROUTER_API_KEY` (optional)                                                                                    |

`DATABASE_URL` now comes from the Compose environment, and the bootstrap `OP_SERVICE_ACCOUNT_TOKEN` still comes from the Docker secret. The image keeps the bundled `op` CLI because Monosecret's 1Password provider shells out to it.

To migrate production:

1. Create the `monochange.dev` item with the sections and fields above, copying each value from its `secretspec/monochange_app/production/<KEY>` item.
2. Install `app/deploy/digitalocean/docker-compose.yml` from this release on the server before the image changes. The new image would treat a leftover `SECRETSPEC_PROVIDER` as an override and fail to start.
3. Deploy, then check `/health`, the app logs, sign-in, and the repository connection link.
4. Delete the old `secretspec/monochange_app/production/<KEY>` items.

Local development uses the `development` profile, which reads the ignored `app/.env`, then the environment, then local defaults, and never contacts 1Password. See "production cutover from SecretSpec to Monosecret" in `app/DEPLOY.md` for the full procedure and rollback.

#### Keep deployment credentials in the `monochange` 1Password vault

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #799](https://github.com/monochange/monochange/pull/799)

`app/deploy/digitalocean/monosecret.toml` now reads `DIGITALOCEAN_ACCESS_TOKEN` from the `deploy` item in the `monochange` vault, through the operator's own signed-in 1Password app. It no longer reads the local system keyring, and the separate `monochange deployment` recovery vault is retired. The same `deploy` item holds recovery copies of `WEBSITE_DEPLOY_SSH_KEY` and the read-only production `OP_SERVICE_ACCOUNT_TOKEN`, next to the app's `monochange.dev` runtime item, so every monochange credential lives in one vault.

Operators who kept the token in the keyring must add it to 1Password once:

| Item     | Field                       | Type     |
| -------- | --------------------------- | -------- |
| `deploy` | `DIGITALOCEAN_ACCESS_TOKEN` | password |

Commands are unchanged:

```bash
ms run --file app/deploy/digitalocean/monosecret.toml --reason "inspect production Droplet" -- devenv shell doctl compute droplet get 606211709
```

The app never reads the `deploy` item, but the production service account can, so keep the DigitalOcean token narrowly scoped and expiring. `app/DEPLOY.md` also now says the old SecretSpec items keep their value in a `password` field, not `value`.

- **Readability formatting across the workspace.** Apply monostyle's formatter-safe whitespace conventions and dprint normalization across every crate — blank-line separation around control flow and consistent formatting only, with no behavior changes. The repository now scores 84.5 overall on monostyle (readability 89.6) and gates future changes through `lint:monostyle`. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #793](https://github.com/monochange/monochange/pull/793)

</details>

## 0.2.3

### 🐛 Fixed

- **Allow release finalization to finish its cache cleanup.** Increase `release-post-merge.timeout-minutes` in `.github/workflows/ci.yml` from `10` to `20`. Pinned tooling setup, CLI compilation, release operations, and cache cleanup share this job deadline. The previous limit canceled release finalization while saving the Rust cache, after tags, draft releases, and the publish dispatch had succeeded. The larger budget leaves time for cleanup without changing release commands, permissions, or deployment checks. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #767](https://github.com/monochange/monochange/pull/767)

#### Use the maintainer identity for automated release pull requests

_Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #766](https://github.com/monochange/monochange/pull/766)

The repository's release workflow now opens release pull requests with the same existing maintainer token used to prepare their commits. Previously, the separate bot token made GitHub choose `github-actions[bot]` as the author of the queued squash commit and add the maintainer as a co-author.

The workflow now uses `RELEASE_PR_MERGE_TOKEN` for both operations. No new credential or permission is required. Existing bot-authored release pull requests must be replaced under the maintainer account before merging when sole maintainer authorship is required; changing the token does not change their author.

- **Verify repository changes through the dashboard.** The native SSR regression suite now delivers signed GitHub installation and repository-selection webhooks through the real API router, reloads the dashboard, and verifies additions, removals, suspension, uninstall and isolation between accounts. A second journey checks that organization repositories disappear when the installer loses ownership, and expired GitHub authorization shows a retry/sign-in state instead of an empty workspace. Only GitHub's external responses are replaced; cookies, SQLite, webhook signature verification and rendering stay real. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #771](https://github.com/monochange/monochange/pull/771)

## 0.2.2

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

- **Resolve production deployment credentials in the environment-bound job.** The website deployment job now runs directly in `ci.yml` with the `website-production` environment, so its SSH key reaches the deployment step without crossing a reusable-workflow secret boundary. The job validates key presence and parsing before building the update and removes the temporary key after use. Operators receive an early error when deployment credentials are missing or malformed. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #759](https://github.com/monochange/monochange/pull/759)

## 0.2.1

### 🐛 Fixed

- **Deliver approved website updates automatically.** Website releases can now reach production after approval instead of stopping before deployment. This restores delivery of the integrated docs, ecosystem icons, and website changelog. Visitors do not need to change any settings. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #754](https://github.com/monochange/monochange/pull/754)
- **Keep prepared website updates moving through approval.** Newly prepared website updates are recognized correctly by their release checks, so an update is not held for a second change note. This removes a timing problem that could delay improvements reaching the website. Visitors do not need to change any settings. _Owner:_ [@ifiokjr](https://github.com/ifiokjr) · _Review:_ [PR #756](https://github.com/monochange/monochange/pull/756)
