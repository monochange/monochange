# monochange_app

The leptoskit server hosts monochange.dev, the projects dashboard, mobile and extension APIs, and Cloud MCP.

## local development

The app uses SQLite by default, so no database service is required. It loads its secrets through [Monosecret](https://monosecret.dev) from `app/monosecret.toml`. The `development` profile reads the ignored `app/.env` first, then the process environment, then local defaults. It never contacts 1Password.

The two web frontends build through their own `leptoskit.toml` configs: `app/leptoskit.toml` (website entry) and `app/projects/leptoskit.toml` (projects entry). Both name the shared `monochange_app` backend. The `build:web` devenv task resolves the provenance-verified CLI, builds both frontends into fresh per-invocation scratch directories under the ignored `.monochange/local/web-build/<run>/`, and only after both builds passed their own bundle reports and budgets runs `scripts/leptoskit-plugin/publish-web-site.ts`, which stages one complete deployment tree, validates it, and promotes it to `app/target/site` — keeping the last good site on any failure. One publication at a time owns the site through its lease, `app/target/.site.publish-lease`; while it is held, every other publication of that site fails without changing anything. The tooling plugin (shared site CSS, split-loader minification, release WASM optimization) runs inside each build's scratch output.

```bash
# Build both frontends (add --release for the size/benchmark gates)
devenv shell build:web
# Serve the assembled site statically through the managed CLI
# (SSR development runs the server binary with LEPTOS_SITE_ROOT instead)
cd app && ../scripts/leptoskit-cli.sh serve --dir target/site
```

An interrupted publication (Ctrl-C, a killed container) leaves its lease behind, and later publications of the site fail closed. The error names the lease, its owner (token, pid, host, start time), the trees it retains, and the recovery command. The publisher never guesses that an owner is dead. Confirm that publisher is not running anywhere, then run the command the error names:

```bash
node scripts/leptoskit-plugin/publish-web-site.ts --site-root app/target/site --recover-abandoned-lease <token>
```

Recovery restores the retained last-good tree when the site root is absent. Otherwise it moves the retained tree aside to `app/target/.site.publish-retained-<token>` for you to inspect and remove. The publisher never removes anything beside the site root by name pattern. Remove these by hand once no publisher is running: a `.site.publish-retired-<token>` directory reported after a cleanup failure, and the older format's `.site-staging-*` and `.site-previous-*` leftovers.

Default database:

```text
sqlite://./monochange_app.sqlite3
```

Override any value, such as `DATABASE_URL` or the GitHub App client credentials, in `app/.env` or the environment:

```bash
DATABASE_URL=sqlite://.devenv/state/monochange_app.sqlite3 LEPTOS_SITE_ROOT=target/site \
  MONOSECRET_PROFILE=development devenv shell -- bash -c 'cd app && cargo run'
```

## tests

```bash
devenv shell cargo test --manifest-path app/Cargo.toml -p monochange_app_db --lib
devenv shell cargo check --manifest-path app/Cargo.toml -p monochange_app
```

Release automation uses the same SQLite database and remains disabled unless `MONOCHANGE_APP_AUTOMATION` is explicitly enabled.

## performance benchmarks and bundle size

Every app pull request runs a Lighthouse suite over the core flows (`/`, `/install`, `/pricing`, `/changelog`, `/book`, a book chapter, `/login`, and the signed-out `/dashboard`) plus a gzip bundle-size check against the committed baseline. Locally, after a release build:

```bash
# from the repository root; build:web builds both frontends into fresh
# scratch outputs and publishes one validated site to app/target/site
devenv shell build:web --release
pnpm bench:website          # Lighthouse against a throwaway local server
pnpm size:website           # compare app/target/site/pkg against the baseline
pnpm size:website:update    # accept a deliberate size change in the same PR
```

The release builds go through the pinned **leptoskit** CLI (`build:web` resolves it from `[workspace.metadata.bin]` and verifies the Git provenance), never cargo-leptos. The tooling plugin (`scripts/leptoskit-plugin/web-assets-plugin.ts`) prepares each build's own scratch bundle inside `leptoskit build`: the Tailwind site CSS, the guarded `__wasm_split.*.js` loader minification (scripts/minify-split-loader.ts), the WOFF2 font subsets, and — in release builds — the guarded WASM re-optimization. It never moves or publishes anything: the SDK's bundle report and `bundle.budget_kib` check read that scratch bundle after the hook, so a build its own budget rejects can never have touched the deployment. Publication is `scripts/leptoskit-plugin/publish-web-site.ts`, which runs only after BOTH builds succeeded: it stages `pkg/site/` + `pkg/projects/`, the public assets, and the fonts from the scratch outputs alone (so removed files and stale chunks cannot survive), verifies both builds compiled byte-identical CSS, precompresses the staged tree (gzip 9 / brotli 11), validates completeness, and promotes it over `app/target/site` with a two-rename swap that keeps the last good site on any failure. The whole publication holds one exclusive lease per destination. The lease directory contains the staging tree and the superseded tree, so concurrent publications of one site fail cleanly instead of interleaving, and sibling destinations stay independent. The window between the two renames is documented in the publisher's header: a reader that opens the site root at that instant sees a missing directory. Every in-repo consumer reads the tree only after `build:web` exits, and production copies the finished tree into the image before anything serves it.

Budgets live in `scripts/website-budgets.json`; the size baseline in `scripts/website-size-baseline.json`. `pnpm bench:website` needs Chrome or Chromium locally (`CHROME_PATH` is honoured). The app CI job fails on budget violations unless `MONOCHANGE_ALLOW_BENCHMARK_BUDGET_FAILURES=true` is set, mirroring the CLI benchmark escape hatch.

The public pages (`/`, `/install`, `/pricing`, `/changelog`, `/book`, and `/login`) are plain HTML built with leptoskit's builders in `crates/monochange_app/src/site`, inside the document shell from `crates/monochange_projects/src/site`. They ship no WASM; `public-chrome.js` adds their menus, theme switch, and docs search.

The signed-in website pages (`/dashboard`, `/account`, `/connect`, and `/auth/callback`) are built the same way. Every form on them posts to a route of its own and answers with a whole page, so they work without JavaScript. `workspace.js` improves them in place: it swaps in only the parts that a form names in `data-parts`, filters the repository lists, and loads slow notices after the page.

The other pages hydrate. Each browser entry is split into per-route WASM chunks (`#[lazy_route]` boundaries, `split = true` in `leptoskit.toml`), so a route loads its code on first navigation, and the projects entry hydrates the product routes from its own bundle.

Every document references the bundles under `/assets/<version>/pkg/…`, where the version is a hash of every built `/pkg` file. Browsers keep those files for a year without revalidating them, and a release that changes the bundle changes every URL. The same files at their plain `/pkg/…` paths, and under any other version, are served with revalidation. The deployment image precompresses them (gzip and brotli) alongside compression at the Caddy edge.

Links that cross between the website and projects entries render with `target="_self"`, so the click loads the other entry as a real document navigation instead of client-side routing into a bundle that does not own the route.

Shared wire DTOs for the website, projects, extension, and native guests live in `crates/monochange_shared`. Class B machine APIs (webhooks, hosted release OIDC, embed SDK) mount through `crates/monochange_backend`.

## deploy

Follow the [leptoskit Cloud deployment checklist](./DEPLOY.md) and [migration runbook](./deploy/CLOUD.md) before moving the existing SQLite database. [Native builds](native/README.md) continue to use the same account and service origin.

## Connect an assistant

Use [Cloud MCP](deploy/MCP.md) for projects, feedback, user voting results and automation reviews. Download assistant plugins from **Account and devices → AI connections**. The leptoskit MCP inventory exposes only explicitly scoped tools. Local repository operations stay in the CLI.

## monochange GitHub App

<!-- {=hostedAppInstallation} -->

The monochange GitHub App connects the repositories you grant it access to and gives your release workflow a bot identity. With the app installed, a GitHub Actions job can create the release commit and the release pull request as the monochange bot without a personal access token or any repository secret. The CLI remains available without the app, and monochange is free.

## Why use the app for release pull requests

A release workflow has two ways to push the release branch without the app, and both have a cost:

- With `GITHUB_TOKEN`, GitHub does not start workflows for the pushed branch or the opened pull request, so the release pull request never runs its own checks.
- With a personal access token, checks run, but the commits belong to a person, the token expires, and every repository needs its own copy of the secret.

The app removes both costs. The workflow proves which repository it runs for with a GitHub Actions OIDC token, and monochange.dev creates the commit and the pull request through the app installation. The commit is verified by GitHub, the pull request triggers your workflows, and one installation covers every repository you select.

## Availability

Sign in at [monochange.dev](https://monochange.dev/login) and open the dashboard to check repository connection availability. When the deployment has a configured GitHub App, **Connect repositories on GitHub** opens that app's installation page. If connection is unavailable, the dashboard says so; the CLI and local release planning remain available.

Website sign-in identifies your account. Installing the GitHub App grants access to the repositories you choose. A connected repository changes nothing until a release workflow opts into the hosted backend.

## Install the GitHub App

When the dashboard offers repository connection:

1. Sign in and choose **Connect repositories on GitHub** in the dashboard.
2. Select the GitHub account or organization that owns the repository. An organization owner may need to approve the installation.
3. Choose **All repositories** for that account, or **Only select repositories** for a smaller selection. Repeat installation for another account or organization when needed.
4. Review the requested access. Metadata read access connects the repository. Contents, pull-request, and issue write access let the bot create release commits, release pull requests, and issues for accepted feedback. Actions and checks access let monochange follow the builds agents run in your CI, re-run or cancel them, and report its own checks, and commit-status read access covers CI that reports statuses. Organization members read access confirms that you still own an organization installation. The app does not request Administration, Secrets, or Workflows access, so it can't change your repository settings or workflow files.
5. Complete installation and return to the dashboard. Refresh the repository list after GitHub delivers the installation webhook. A repository that is not listed cannot use the hosted backend yet.

Personal installations belong to the account owner. Organization installations appear for the user who installed the app while GitHub confirms they remain an organization owner; the dashboard does not automatically share them with every organization member.

You can change the selected repositories, suspend access, or uninstall the app in GitHub's installed-app settings. Installing the bot does not publish packages automatically.

## When the app asks for more access

When monochange starts requesting a new permission, GitHub emails the owner of each account where the app is installed and keeps that installation on the access it already approved until an owner accepts the request. The dashboard lists every connected account that is still waiting, with the permissions it is missing and a **Review on GitHub** link to the installation's settings, where an owner accepts the request. Signing in to monochange again is not needed: the bot's access comes from the installation, and your sign-in follows it once the request is approved.

## Connect the release workflow

Run the release workflow's commit and pull-request steps on the hosted backend. The simplest way is to set `MONOCHANGE_RELEASE_BACKEND=hosted` on the release job, which moves every `CommitRelease` and `OpenReleaseRequest` step to the hosted backend without editing `monochange.toml`. Local runs and pull-request preflight jobs keep the configured backend:

```toml
[cli.release]
steps = [
	{ type = "PrepareRelease", name = "plan release", allow_empty_changesets = true },
	{ type = "CommitRelease", name = "commit release", inputs = { stage_all = true } },
	{ type = "OpenReleaseRequest", name = "open release request" },
]
```

When `CommitRelease` sets `stage_all = true`, the hosted commit also carries every other changed, added, or deleted file in the workspace, such as lockfiles or generated files that earlier `Command` steps rewrote, matching the local backend's `git add --all`. Files that `.gitignore` excludes are left out.

Then give the job `id-token: write`, `contents: write`, and the workflow's `GITHUB_TOKEN`:

```yaml
jobs:
  release-pr:
    runs-on: ubuntu-latest
    permissions:
      contents: write
      pull-requests: read
      id-token: write
    steps:
      - uses: actions/checkout@v5
        with:
          fetch-depth: 0
          persist-credentials: false
      - run: npm install --global @monochange/cli
      - run: monochange run release
        env:
          MONOCHANGE_RELEASE_BACKEND: hosted
          GH_TOKEN: ${{ secrets.GITHUB_TOKEN }}
```

The job no longer needs a personal access token, `gh auth setup-git`, or a `git config user.name` step. The hosted backend authenticates with the job's OIDC token, so a job without `id-token: write` fails with `hosted CommitRelease token auth requires MONOCHANGE_TOKEN`. The `MONOCHANGE_TOKEN` fallback is for deployments that configure an API token; monochange.dev does not issue per-user tokens, so use GitHub Actions for hosted release commits.

### How the release commit is built

The CLI uploads the release files to the repository as git blobs and a tree with `GITHUB_TOKEN` (or `GH_TOKEN`), then sends monochange.dev only the tree id, the base commit, and the commit message. monochange.dev creates the commit on that tree through the app installation and moves the release branch, so the commit is verified and belongs to the bot. `contents: write` is what lets `GITHUB_TOKEN` create blobs and trees. Blobs and trees are not commits: uploading them pushes no branch and starts no workflow, and nothing in the repository refers to them until the bot commits. The token is also used for read-only lookups, such as linking changelog entries to their pull requests.

Without a token, or when the token lacks `contents: write`, the CLI prints a warning and sends the file contents to monochange.dev instead, which creates the blobs and the tree itself. That fallback only accepts UTF-8 text files and requests up to 8 MiB, so grant `contents: write` for binary files or very large changelogs.

To keep the backend in `monochange.toml` instead of the environment, set `commit_backend = "hosted"` on `CommitRelease` and `backend = "hosted"` on `OpenReleaseRequest`. A step input or command-line flag, such as `--commit-backend local`, still wins over `MONOCHANGE_RELEASE_BACKEND`.

The release branch only exists on GitHub after a hosted run. A later step that reads it, such as `monochange step release-record --from monochange/release/release`, must fetch it first with `git fetch origin "+refs/heads/monochange/release/release:refs/heads/monochange/release/release"`.

Every run rebuilds the release pull request branch from `[source.pull_requests].base` and the bot replaces the previous release commit, so each push refreshes the open release pull request. A run whose base branch moved while it was preparing the release fails with a conflict and leaves the refresh to the run for the newer commit. The bot only replaces monochange release branches: the branch must be named `<branch_prefix>/release`, which `monochange step commit-release`, `monochange step open-release-request`, and a `[cli.release]` workflow produce, and it must not be the repository's default branch. Workflows with other names, such as `[cli.release-pr]`, get `<branch_prefix>/release-pr`; the first run creates that branch, but later runs fail with a conflict until the branch is deleted. The bot never writes files under `.git` or `.github/workflows`: monochange.dev refuses uploaded paths there and refuses a tree whose `.github/workflows` differs from the base commit's.

### Dispatch a workflow in another repository

The same app installation can dispatch a workflow in another repository owned by the same account or organization. This lets a CLI release prepare the matching actions release without storing a personal access token in either repository:

```yaml
- run: monochange gh workflow run release.yml --repo monochange/actions --ref main
```

The command sends the request to monochange.dev, which checks that the calling repository and the target repository belong to the same app installation and starts the existing workflow with the installation token. A GitHub Actions job must grant `id-token: write`, and the installation must grant the Actions write permission the app already requests for release automation. Use `--field KEY=VALUE` for workflow inputs and `--dry-run` to validate the target without starting a run. Local runs need `--hosted-auth token` and a deployment `MONOCHANGE_TOKEN`; the public app does not issue per-user tokens, so use GitHub Actions for unattended dispatches. The target repository must be connected to the app in the dashboard. The app does not need Workflows write access: it dispatches an existing workflow and never edits workflow files.

Keep your repository's branch protection and required checks enabled. Review and merge the bot's release pull request through your normal process; registry publishing remains a separate workflow.

<!-- {/hostedAppInstallation} -->

## Hosted backend configuration

Endpoints (all under `monochange.dev` in production):

- `POST /api/github/webhooks` — installation lifecycle events; verifies the `X-Hub-Signature-256` HMAC with the app webhook secret and keeps the `installations` and `repositories` tables in sync.
- `POST /api/hosted_release_commit` — hosted `CommitRelease` backend, a leptoskit RPC operation (`#[api]`, JSON in and out, argument `request`). Authenticates with a GitHub Actions OIDC token (audience `monochange.dev`) or the `MONOCHANGE_TOKEN` API token, mints a one-hour installation token, and creates blobs/tree/commit through the Git Database API with a branch-moved guard.
- `POST /api/hosted_release_request` — hosted `OpenReleaseRequest` backend, a leptoskit RPC operation. Opens or updates the release pull request under the bot identity, applies configured labels, and enables auto-merge when requested.
- `POST /api/hosted_workflow_dispatch` — hosted workflow dispatch for `monochange gh workflow run`, a leptoskit RPC operation.
- `POST /api/hosted_ci_decide` — hosted CI job-decision proxy, a public leptoskit RPC operation (`#[api]`, JSON in and out, argument `request`). Authenticates exclusively with a GitHub Actions OIDC token (audience `https://monochange.dev`; `MONOCHANGE_TOKEN` and `MONOCHANGE_OIDC_AUDIENCE` are not accepted), verifies an active GitHub App installation, and enforces the 60 requests/hour per-repository limit before reading the body (capped at 256 KiB). Personal model keys apply only to repositories owned by a user account; organization repositories use only the organization's key. Answers failures with the HTTP status and a `{"status", "error", "message"}` JSON body; has no REST alias. Existing installations start working with hosted CI-decide after one dashboard visit by someone with access to them, or after any installation webhook.

The hosted release operations verify the bearer token before reading the body (release commits accept up to 8 MiB) and answer failures with the HTTP status and a `{"status", "message"}` JSON body. `POST /api/release-commits`, `POST /api/release-requests`, and `POST /api/workflow-dispatches` remain as REST aliases for monochange CLIs released before the RPC operations; both run the same code.

Required runtime secrets (beyond the website's OAuth secrets):

- `GITHUB_APP_ID` — the monochange GitHub App id.
- `GITHUB_APP_PRIVATE_KEY` — the app private key (PEM).
- `GITHUB_APP_WEBHOOK_SECRET` — the app webhook secret.
- `MONOCHANGE_OIDC_AUDIENCE` — the audience required in OIDC tokens (defaults to `monochange.dev`).
- `MONOCHANGE_TOKEN` — the API token offered to repositories as the non-OIDC fallback secret, resolved through Monosecret like the other secrets (optional; omit or leave empty to require OIDC only).

When the app credentials are absent the website still runs; the hosted endpoints respond with `503` until the deployment configures them.

## Website versions and release notes

<!-- {=websiteReleaseNotes} -->

The website at [monochange.dev](https://monochange.dev/changelog) uses monochange to version itself and display user-facing release notes. Its version is independent of the CLI. A website release never publishes a Cargo package.

## Register a website release target

The application keeps its version in `app/crates/monochange_app/Cargo.toml`. Register that private Cargo package with a namespaced release identity:

```toml
[package.monochange_app]
path = "app/crates/monochange_app"
additional_paths = ["app/**", "Dockerfile", ".github/workflows/ci.yml"]
publish = { enabled = false }
changelog = false
tag = true
release = true
version_format = "namespaced"
release_title = "monochange.dev {{ version }}"
changelog_version_title = "{{ version }}"
ignore_ecosystem_versioned_files = true
```

`changelog = false` disables the implicit developer-facing file for this target. The named outputs below retain developer notes separately from the public website history. `publish.enabled = false` keeps the application out of registry publication while retaining versioning and release records. `ignore_ecosystem_versioned_files = true` avoids stamping the repository's root Cargo manifest with the website version. The Cargo adapter still updates the app's native manifest and lockfile.

## Write for website users

Types choose the audience stream. Declare a website stream and types for features, fixes, and changes requiring user action:

```toml
[changelog.streams.website]
description = "Product updates for monochange.dev users. Excludes deployment, CI, credentials, and internal maintenance intended only for developers or operators."

[changelog.types]
website_feature = { bump = "minor", section = "website_added", stream = "website" }
website_fix = { bump = "patch", section = "website_fixed", stream = "website" }
website_change = { bump = "major", section = "website_changed", stream = "website" }

[changelog.sections]
website_added = { heading = "New", priority = 20 }
website_fixed = { heading = "Improved", priority = 30 }
website_changed = { heading = "Changed", priority = 10 }
```

Each changeset describes an outcome that visitors can recognize:

```markdown
---
monochange_app: website_feature
---

# Follow what's new on monochange.dev

Read website updates on the What's new page, with versions separate from the CLI.
```

The same `monochange_app` package uses default-stream types such as `fix` for deployment credentials, CI, and internal maintenance intended only for operators. Those changes need no website entry. When a change also affects visitors, write a separate website changeset describing that visible outcome. Bumps follow the repository's SemVer policy, including its policy for versions below 1.0.

## Generate Markdown and JSON from the same notes

Keep a developer changelog alongside the cumulative website Markdown output and one immutable public JSON file per website version:

```toml
[changelog.outputs.website_developer]
stream = "default"
targets = ["monochange_app"]
path = "app/developer-changelog.md"
format = "keep_a_changelog"
mode = "append"
initial_header = "# Developer updates for monochange.dev\n\nRelease notes for website developers and operators.\n"

[changelog.outputs.website]
stream = "website"
targets = ["monochange_app"]
path = "app/changelog.md"
format = "keep_a_changelog"
mode = "append"
initial_header = "# What's new on monochange.dev\n\nUser-facing website release notes.\n"

[changelog.outputs.website_json]
stream = "website"
targets = ["monochange_app"]
path = "app/public/releases/{{ version }}.json"
format = "json"
mode = "release"
```

Change section headings, priorities, or Markdown entry templates in `monochange.toml`. JSON keeps structured entry fields such as `summary`, `details_markdown`, `stream`, and provenance. Markdown templates do not turn those fields into Markdown strings.

Preview the named output before preparing a release:

```bash
monochange step validate
monochange preview --format json
monochange notes --output website_json --target monochange_app
monochange notes --output website_developer --target monochange_app
```

Inspect `output`, `stream`, `owner_id`, and `path` in the dry-run artifacts. The notes command renders prospective notes without changing package versions or consuming changesets. Release preparation commits the JSON files with the version bump and the durable release record.

## Render the notes in your product

The website's `get_website_releases` server function reads the JSON artifacts shipped in its application image. It validates version filenames and stream identity, sorts versions with SemVer, and converts Markdown details to sanitized HTML. Leptos renders summaries as escaped text. A missing history has an explicit first-release state; malformed files produce an error instead of silently removing updates.

The `/changelog` components and stylesheet own the visual layout. Change those files to customize the presentation without changing the release-note generator. The public JSON files at `/releases/<version>.json` can also feed another website, an in-app update view, or an update feed.

## Deploy after release approval

The existing release workflow prepares a release PR. A maintainer approves and merges that PR through the repository's required checks. Post-merge automation in `ci.yml` creates release tags and draft releases. The separate `app.yml` workflow runs its `website-deployment` job only when the release record contains `monochange_app`, and waits for that release's tag before it builds.

The deployment job verifies the commit, tag and recorded website artifacts, then builds and smoke-tests a Linux image. The pinned leptoskit CLI uploads the verified source to leptoskit Cloud for a production build. The server requires an encrypted backup before running SQLite migrations. Public health, JSON and changelog checks must pass before automation publishes the website's GitHub release with the recorded user notes. CLI publication remains separate.

Configure `LEPTOSKIT_CLOUD_ORG` and the project deployment secret `LEPTOSKIT_CLOUD_TOKEN` in the protected `website-production` Actions environment. Restrict that environment to `main`. Runtime keys and backup credentials belong in Cloud. Follow the [Cloud migration and recovery guide](https://github.com/monochange/monochange/blob/main/app/deploy/CLOUD.md) before approving the first deployment.

Production deployments run one at a time. A failed job leaves the release as a draft. Check the migrations, latest backup and any writes since cutover before retrying or rolling back. Re-run the failed deployment after fixing its cause.

<!-- {/websiteReleaseNotes} -->
