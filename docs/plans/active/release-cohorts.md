# Release cohorts: independent release PRs for parts of one repository

**Status**: the CLI and its documentation are complete; hosted follow-ups remain (updated 2026-12-24, direction approved 2026-12-21) **Owner**: release automation

## Status

**Shipped**

- **CLI (L1–L10).** Configuration, planning, release pull requests, cross-cohort bumps, readiness checks, prerelease state, affected-cohort selection, frozen cuts, a guard for merged cuts without a tag, and one sync pull request for all cohorts.
- **Tests (L12).** `crates/monochange_integration_tests/tests/cohorts_*.rs` cover every row of the scenario matrix. All 1,036 viable mutants of the cohort modules are caught, except nine that change nothing. `scripts/mutation-testing.sh --cohorts` repeats the sweep by hand; it is not scheduled, because #896 removed the mutation testing workflow.
- **Hosted app (part of L11).** `/refresh` stays within one cohort (#1029), the setup pull request can enable cuts for one cohort (#1031), and a cohort release marks only the feedback it contains as shipped.
- **Actions (A2).** `release-pr`, `post-merge-release`, and `merge` accept `cohort`, and a `/refresh` comment refreshes only the pull request it was written on. `release-pr` also prepares and commits the release before it opens the pull request. This is on the default branch of `monochange/actions`, but not in a release yet.
- **Documentation (L13).** The [release cohorts guide](../../src/guide/18-release-cohorts.md), the frozen cuts guide, the key reference, [`examples/release-cohorts/`](../../../examples/release-cohorts/README.md), and the agent skill.

**Left out on purpose**

- Hosted merge counting per cohort. `monochange.dev` counts merges for the whole repository, so it cannot recommend cuts for one cohort.
- Hosted release schedules per cohort.
- Using cohorts for monochange's own releases. That changes how monochange ships and needs the maintainer's approval.

**Remaining**

- Release `monochange/actions` with the cohort inputs and the `release-pr` fix.
- Close the last window of the hosted backend. The app reads the frozen branch again right before it replaces it, but GitHub's refs API cannot make the update conditional, so a merge between these two requests is still overwritten. GraphQL `updateRefs` with `beforeOid` could close it.

**Where the behavior differs from this plan**

- `sync-release` has no `cohort` input. One run covers every cohort, so it needs none. No action loops over `cohorts list`; workflows build a matrix from it.
- `--cohort all` works with `preview` and with commands that only plan. Commands that commit or open a pull request reject it, even with `--dry-run`.
- A handoff updates a version in `[workspace.dependencies]` even when its range already allows the new version.
- `cut.source_commit = "latest_green"` skips the commit whose push started the release job, because that job is a pending check on it. The example uses `"head"`.

## Problem

A repository often ships several things with different owners and cadences: a backend service, a frontend app, and public SDKs. Today monochange plans **one** release from **every** pending changeset. Any bump anywhere joins the single release PR, and merging that PR releases everything at once. A team that wants to ship the backend now and hold the SDK cannot do so without hand-editing changesets.

The planning engine is single-release by construction:

- `discover_changeset_paths` loads every `.changeset/*.md` with no filter (`crates/monochange/src/changesets.rs:314-350`).
- `PrepareRelease` accepts only `format`, `write_empty_release_record`, `release_json`, `from`, and `refresh`. It has no package, group, or scope input (`crates/monochange_core/src/lib.rs:5116-5124`).
- After planning, every changeset file is deleted unless a prerelease rule keeps it, including files whose targets did not release (`crates/monochange/src/workspace_ops.rs:3441-3464`).
- `SourceConfiguration` has exactly one `pull_requests` table (`crates/monochange_core/src/lib.rs:8007-8020`).

This repository feels the pain itself. The `app`, `extension`, and Flutter feedback packages ride the CLI release PR. Recent fixes worked around that coupling:

- #959 publishes the Flutter feedback package from its own tag.
- `0473b25e` keeps the native and extension Cargo locks in sync with app releases.
- #920 resolves website notes for developer-only app releases.

## Proposal in one sentence

> A **release cohort** is a named, disjoint set of release owners (packages and groups) that is planned, reviewed, merged, tagged, and published through **its own** release PR. Merging one cohort's PR releases only that cohort and consumes only that cohort's changesets.

## How cohorts relate to existing concepts

| Concept                         | What it shares                   | Relationship to a cohort                                                |
| ------------------------------- | -------------------------------- | ----------------------------------------------------------------------- |
| `[group.*]`                     | One version and one tag identity | A group sits wholly inside one cohort. A cohort holds many groups.      |
| `[changelog.streams]`/`outputs` | Audience of release notes        | Orthogonal. A cohort can carry several streams.                         |
| Prerelease "release lane"       | Prerelease behavior              | Subdivides a cohort. `shares_release_lane` stays as is (`lib.rs:8721`). |
| `strategy = "cut"`              | How a release PR is staged       | Becomes a **per-cohort** choice.                                        |
| `[source.pull_requests]`        | Release PR defaults              | Defaults that each cohort can override.                                 |

Without any `[cohort.*]` table, every owner belongs to the implicit `default` cohort. Behavior is then byte-for-byte what ships today (see "Backwards compatibility guarantee").

## Configuration

```toml
[cohort.backend]
members = ["api", "worker", "api-types"] # package or group ids (one shared namespace)

[cohort.backend.pull_requests] # overrides [source.pull_requests] for this cohort
strategy = "cut" # hot cohort: frozen cuts
title = "chore(release): backend {{ cut_id }}"

[cohort.frontend]
members = ["web"] # rolling by default

[cohort.sdk]
members = ["sdk"] # a [group.sdk] with sdk-core, web-sdk, ...
latest = false # never move GitHub's "Latest" badge
cross_cohort_bumps = "handoff" # "handoff" (default) | "ignore" | "error"
```

### Pinned semantics

**Cohort ids**

- Match `^[a-z0-9]+(?:[-_][a-z0-9]+)*$`, so each id is a valid branch segment and label suffix.
- `default`, `release`, and `all` are reserved.
- Cohort ids live in their own namespace, separate from package and group ids.

**Members and the default cohort**

- `members` is a non-empty list of package or group ids.
- Every configured owner that is not a member of a named cohort belongs to the implicit `default` cohort.
- `[cohort.default]` cannot be declared. The default cohort is configured through `[source.pull_requests]` exactly as today.

**`[cohort.<id>.pull_requests]` overrides**

- It accepts the same keys as `[source.pull_requests]` except `enabled`, `base`, and `branch_prefix`, which stay repository-wide.
- That covers `strategy`, `title`, `commit_subject`, `labels`, `auto_merge`, `verified_commits`, `body_style`, `max_body_chars`, and the `cut` sub-table.
- An omitted key inherits the `[source.pull_requests]` value. The `sync` sub-table is repository-wide (decision 4).

**Branch names**

- A named cohort's rolling head branch is `{branch_prefix}/{cohort}`, for example `monochange/release/backend`. This holds regardless of the CLI command name.
- The default cohort keeps today's `release_pull_request_branch(prefix, command)` derivation (`crates/monochange_hosting/src/lib.rs:154-181`).
- A named cohort's cut branches are `release/{cohort}/{{ cut_id }}` for the base and `{branch_prefix}/{cohort}/{cut_id}` for the head. The base template default becomes `release/{{ cohort }}/{{ cut_id }}` for named cohorts.

**Titles, commit subjects, and labels**

- `{{ cohort }}` renders in the title, the commit subject, and the cut and sync templates.
- If a named cohort's effective title or commit-subject template lacks `{{ cohort }}`, monochange appends `({{ cohort }})`. Every cohort PR therefore keeps the `chore(release):` prefix and stays distinguishable.
- Named cohorts also get a `release:{cohort}` label on top of the inherited labels.

**Templates and step context**

- `{{ cohort }}` is also available in `[cli.*]` step `when` expressions and in `Command` step templates.
- This lets a workflow gate cohort-specific steps, for example `when = "{{ cohort == 'cli' }}"`.

**CLI selection**

- The release-planning and release-request steps take a `cohort` input: `PrepareRelease`, `CommitRelease`, `OpenReleaseRequest`, and any `[cli.*]` workflow containing them.
- With cohorts configured, the input is **required**, because one working tree can hold only one cohort's release. Without it the command fails with "this workspace defines release cohorts; pass --cohort <id> (one of: …)".
- `default` is always a valid value.
- `--cohort all` is accepted only together with `--dry-run`. It prints every cohort's plan, and `--format json` returns an array keyed by cohort.
- Without cohorts configured, `--cohort` is optional and accepts only `default`.

**`monochange cohorts list [--format json]`**

- Prints each cohort's `id`, `members` (owners), `pending_changesets` (count and paths), `release_branch`, `strategy`, and `latest`.
- CI uses it to build a job matrix.

**The `latest` flag**

- `latest` is optional.
- When cohorts are configured, `PublishRelease` sends `make_latest` explicitly.
- By default, the only latest cohort is the one holding the `version_format = "primary"` owner. With no primary owner, the `default` cohort is latest.
- At most one cohort may set `latest = true`.
- Without cohorts, `PublishRelease` behaves exactly as today and does not send `make_latest`.

**Release records**

- `ReleaseRecord.cohort: Option<String>` is serialized only for named cohorts.
- `ReleaseRecord.handoff_changesets: Vec<String>` is serialized only when non-empty.
- A named cohort's record directory is `.monochange/releases/{cohort}-{hash}/release.json`. The default cohort keeps `{hash}`.
- The cut-meta JSON gains `cohort`.

### Interim guards that keep `main` releasable

Layers merge to `main` one at a time, and a release may be cut between layers. Each guard below makes an unfinished combination fail loudly in `monochange step validate` and in planning instead of misbehaving. Each guard is removed by the layer that implements its feature.

| Guard (error)                                                                           | Added in | Removed in |
| --------------------------------------------------------------------------------------- | -------- | ---------- |
| `[cohort.*]` is declared, but cohort-scoped planning is not available yet               | L3       | L4         |
| A named cohort, or `[source.pull_requests]` when cohorts exist, uses `strategy = "cut"` | L3       | L9         |
| A propagated bump would cross cohorts; the message names the edge (`api-types` → `sdk`) | L4       | L6         |

All three guards are gone. L9 removed the last one, so cohorts can mix `strategy = "cut"` and `strategy = "rolling"`.

## Invariants (validated by `monochange step validate`)

1. **Disjoint ownership.** Each package or group is in at most one cohort, and unassigned owners fall into `default`.
2. **Groups are atomic.** A group's members cannot be listed in a different cohort than the group. Listing a member of a group that is itself in a cohort is an error that names the group.
3. **Shared version sources stay together.** These must be in one cohort:
   - packages that inherit `[workspace.package].version`;
   - packages that share a `versioned_files` entry, including glob matches.

   The root `Cargo.toml` rewrite happens in `crates/monochange_cargo/src/lib.rs:1884-2010`.
4. **One writer per changelog file.** A package, group, or named-output path can be written only by owners of one cohort. Append-mode outputs that span cohorts are rejected.
5. **One cohort per changeset.** After group expansion, a changeset's targets must resolve to one cohort.
   - This mirrors the mixed-stream rejection (`crates/monochange_config/src/lib.rs:3425-3440`).
   - The error names both cohorts and tells the author to split the file.
   - `monochange change` writes one file per cohort automatically when the author picks packages across cohorts.
6. **At most one latest cohort.** No more than one cohort may have `latest = true`.
7. **Unique cut branches.** When more than one cohort uses `strategy = "cut"`, every cohort's effective cut branch template must include `{{ cohort }}`. The default templates do.

Invariant 5 is the decision that keeps everything else simple. A changeset's lifecycle stays atomic: it is deleted exactly when its cohort releases, so there is no partial-consumption ledger to drift or conflict. Authors already split files when a change matters to two audiences, so splitting per cohort is a familiar habit.

## Planning, scoped to one cohort

With `--cohort <id>`:

1. Discovery and the dependency graph stay workspace-wide, so versions, groups, and dependency edges still resolve correctly.
2. Only changesets whose targets resolve to the cohort are loaded as signals. Other cohorts' changesets are ignored and never deleted.
3. Propagation stays inside the cohort. A propagated bump that crosses into another cohort is handled by the consuming cohort's `cross_cohort_bumps` policy (next section). Before L6 it is an interim-guard error.
4. Lockfile commands and manifest writes run as today. Writes outside the cohort are limited to dependency-constraint lines, lockfiles, and hand-off changesets.
5. The release record carries `cohort` and uses the cohort-prefixed directory. `git log -- '.monochange/releases/backend-*'` therefore finds a cohort's history cheaply.
6. `previous_release_versioning` becomes per cohort. Today it takes the single newest record of any kind (`workspace_ops.rs:4056-4089`, `release_cut.rs:353-373`).
7. Local caches under `.monochange/local/` get a cohort key for named cohorts:
   - `release-manifest.json`
   - `prepared-release-cache.json`
   - the dedup index
   - `sync-release-report.json`
8. "No releaseable packages" becomes a per-cohort outcome. `OpenReleaseRequest` closes the cohort's open release PR when the cohort has nothing pending, instead of failing.

## Dependencies across cohorts

Example: `sdk` (sdk cohort) depends on `api-types` (backend cohort) through a workspace path dependency. Today the graph propagates a parent bump to `sdk` and releases both together (`crates/monochange_graph/src/lib.rs:224-286`). With cohorts, `sdk` cannot ride the backend PR.

The **consuming** cohort chooses a policy with `[cohort.<id>].cross_cohort_bumps`. The default cohort uses `handoff`.

- **`handoff` (default).** The backend release commit does two things outside its cohort:
  - it updates the dependency constraint in `sdk`'s manifest when the new version falls outside it, because a major bump would otherwise break the workspace build;
  - it writes a generated changeset, `.changeset/handoff-<hash>.md`, containing `sdk: patch`, `caused_by: api-types`, and the body "Updated `api-types` to 1.5.0".

  The sdk cohort's next release PR picks this changeset up through the normal path. The backend record lists it under `handoff_changesets`. This is symmetric with `deleted_changesets`, so the sync knows which hand-offs to bring to the base branch.
- **`ignore`.** No bump. Use this for deployments that build from `main` anyway, such as this repo's `app` cohort, which consumes CLI crates by path and is never published.
- **`error`.** Fail planning. Use this to keep cohorts dependency-closed.

**Dependency fence.** Suppose an sdk package depends on a backend package that has unreleased changesets on `main`. Releasing the sdk first could then publish code against an older upstream. `cargo publish` verification catches this; npm does not. The fence has two parts:

- The cohort's release PR body lists such upstream cohorts.
- `publish readiness` gains a check that each cross-cohort internal dependency's required version is already on the registry. The check warns by default and can be set to block.

**A hand-off waits for the upstream version (decided 2026-12-24).** A hand-off becomes pending when the upstream version is on the base branch: with the merge for a rolling upstream, and with the sync for a cut. Planning used to read hand-offs from published cuts as well. The consumer's release then required a version that its own commit did not contain, so `cargo metadata` and `cargo publish` failed. Two rules follow:

- Until the sync, the consumer plans without the hand-off. Its own changesets still release, with the constraints it has. `cohorts list` and `cohorts affected` report the hand-off under `waiting_handoffs`, and preparing a release warns about it.
- A release takes the versions of other cohorts from the checked-out commit. Only its own cohort continues from the newest tag. This holds under every policy, because `ignore` also raises constraints when the consumer releases.

A cohort never writes another cohort's version, so writing the upstream manifest in the consumer's release was not an option.

`cohort::CohortListEntry` gained the public field `waiting_handoffs`. Change classification reports `cargo/public-api/public_api/modified/struct/cohort::CohortListEntry` as breaking. No published version has the struct: `crates/monochange/src/cohort.rs` does not exist in `v0.27.0`, so `patch` is enough.

The sync replays the constraints that a release raised. It compares each release commit with its parent, and applies a changed constraint on another cohort's package only when `main` still has the parent's value. A constraint that someone changed on `main` since the cut therefore stays.

## Conflicts between concurrent cohort PRs

Each cohort's release commit writes a set _W_:

- the cohort's manifests and changelogs;
- its record directory;
- hand-off changesets;
- dependency-constraint lines;
- lockfiles.

Only the last two can overlap between cohorts.

| Shared file                         | Resolution                                                                                           |
| ----------------------------------- | ---------------------------------------------------------------------------------------------------- |
| `Cargo.lock`, `pnpm-lock.yaml`, …   | Regenerated. A rolling PR that conflicts is rebuilt on the new `main`.                               |
| `.monochange/prerelease-state.json` | Sharded to `.monochange/prerelease-state/<cohort>.json`. The `default` cohort keeps the legacy path. |
| `[workspace.dependencies]` lines    | Line-local, so git merges them cleanly in most cases. A conflict triggers a rebuild.                 |
| Group changelogs, named outputs     | Prevented by invariants 3 and 4.                                                                     |
| GitHub "Latest" release             | Per-cohort `latest`.                                                                                 |

**Why `latest` matters.** GitHub marks exactly one release per repository as **Latest**. That release:

- appears in the repository sidebar;
- is the target `/releases/latest` redirects to;
- is what `GET /releases/latest` and `/releases/latest/download/<asset>` install links resolve to.

When a release is published, GitHub's default `make_latest=true` moves the badge to it. monochange's `PublishRelease` never sets `make_latest`. With cohorts, an SDK release published after the CLI release would take the badge, and every "latest" install link would point at SDK assets.

## Velocity: cohorts multiply what frozen cuts already do

Frozen cuts solve "main moves faster than release CI" for one release PR. Cohorts attack the same problem from the other side: **most merges are irrelevant to most cohorts**.

1. **Regenerate only affected PRs (rolling).** Each cohort's PR body stores a fingerprint: `<!-- monochange:cohort-meta {"cohort":"backend","changesets":"<hash>","writes":"<hash of W at base>"} -->`. On a push to `main`, a cohort's PR is regenerated only if one of these holds:
   - its changeset set changed;
   - any file in _W_ changed between the PR's base and the new `main`;
   - GitHub reports the PR as `dirty`;
   - branch protection requires up-to-date branches.

   The producer writes `v1:<sha256>` digests, and keeps the marker without them when it cannot vouch for every input. `writes` also covers the configuration, the release state, and the listed upstream cohorts. The consumer compares a dry-run release request built on the new `main` with the open pull request through `parse_cohort_fingerprint`, treats a missing or different fingerprint as out of date, and asks the provider for the last two conditions.

   A frontend-only merge then no longer cancels the backend or SDK release PR CI. `monochange cohorts affected --since <sha> --format json` drives the matching CI job matrix.
2. **Strategy per cohort.** A hot cohort uses `strategy = "cut"` and a slow one stays `rolling`. Cut + `bookkeeping_only` + `version_source = "tag"` on the hot cohort never touches manifests or lockfiles on `main`, so it never makes the other cohorts' rolling PRs stale.
3. **Hosted velocity per cohort.** `monochange.dev` attributes merges to cohorts by changed paths and recommends cuts only for hot cohorts. The setup PR then patches only `[cohort.<id>.pull_requests]`.

## Making frozen cuts cohort-aware

| Today                                                                                                                                            | With cohorts                                                                                                |
| ------------------------------------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------- |
| `find_active_cut_pull_request` returns the **first** open PR under `branch_prefix` (`monochange_github/src/lib.rs:1716-1753`)                    | Filters by `{branch_prefix}/{cohort}/` **and** the cut-meta `cohort`. There is one open cut **per cohort**. |
| An open cut anywhere makes every prepare banner-only (`cli_runtime.rs:1269-1300`)                                                                | Sticky applies per cohort.                                                                                  |
| `cut_id` comes from the primary tag, the single target, `v{version}`, or `batch-<hash>` (`monochange_hosting/src/cut.rs:73-117`)                 | Resolved within the cohort's targets. Branches are namespaced by cohort.                                    |
| The banner counts every commit and changeset since `cut_base_commit` (`release_cut.rs:376-412`)                                                  | Counts only the cohort's changesets and the commits that touch cohort-owned paths.                          |
| `/refresh` refreshes whichever cut the lookup finds, and the action does not pass a PR number (`actions/src/actions/release-pr/index.ts:69-118`) | The action passes `--pull-request <n>`, and the CLI resolves the cohort from that PR's cut-meta.            |
| The hosted `verify_supersedable` checks only the branch-series prefix (`app/.../github_app.rs:752-782`)                                          | The series includes the cohort segment.                                                                     |
| Changelog carry-forward replays **every** unsynced record (`release_cut.rs:261-350`)                                                             | Carries forward only same-cohort records.                                                                   |
| The consumed-changeset filter unions all unsynced records (`release_cut.rs:240-257`)                                                             | Already correct, because changesets are single-cohort.                                                      |
| One sync branch, and the report's `cut_id` is only the last tag (`release_cut.rs:415-709`, `:690`)                                               | **One coalesced sync PR for all cohorts.** Its title lists the tags.                                        |

Rolling cohorts become record-aware as soon as any cohort uses cuts, so they skip changesets that a cut released before its sync. Today record-aware planning is gated on the cut strategy (`workspace_ops.rs:2164-2177`).

Status after L9: every row holds in the CLI, apart from the ones owned by other layers. The hosted `verify_supersedable` check belongs to L11, the action's `--pull-request` input to A2, and the sync pull request's title to L10. All three have landed since. Running the commands end to end also settled these points:

- **Checkout.** `CommitRelease` and `OpenReleaseRequest` refuse to release a cohort from another cohort's cut head or frozen base branch. The release would otherwise carry the other cohort's release commit. A detached checkout cannot be attributed to a cohort and is not refused.
- **Pending changesets.** `cohorts list`, `cohorts affected`, and the upstream list in release requests leave out changesets that a published cut already released, although they stay on `main` until the sync.
- **Empty cut cohorts.** Only rolling release requests are closed when a cohort has nothing to release. An open cut stays open until a maintainer merges or closes it.

Known limits:

- `cohorts affected` selects a cut cohort when its next release would change, not when only the banner's commit count would.
- `--cohort all --dry-run` plans from the checked-out commit and ignores `source_commit = "latest_green"`.

Found by the L12 scenarios and the hand-off fix. Both need a design decision:

- **The sync does not update the `versioned_files` of a group.** `plan_synced_manifest_versions` builds a plan without groups, so those files keep the old version on `main` until the group's next release. This also happens without cohorts, and did before them.
- **A second cut of one cohort before the sync can require a version that its commit does not contain.** The first cut releases `worker` 1.1.0. The second cut releases only `api`, which depends on `worker`, and writes `worker = "1.1.0"` while the manifest of `worker` still says 1.0.0. `cargo metadata` fails in that commit. A cohort continues from its own tags, so waiting for the sync does not apply here.

## Post-merge, tagging, publishing, deploying

- **Release commits.** A release commit is still "a commit that adds a non-synced `release.json`". Each merge adds exactly one cohort's record. Lookups for "previous release" filter by cohort.
- **`tag-release`** and **`publish-packages`** are record-scoped, so they act only on the cohort's owners. Their JSON output gains `cohort`.
- **Deploys.** `post-merge-release` outputs `cohort` and `tags`, and workflows route deploy jobs on them (`if: needs.release.outputs.cohort == 'backend'`). A deployment is a cohort whose owners have `publish = { enabled = false }`.
- **`merge` action.** It gains a `cohort` input, replacing today's "Expected exactly one open release pull request" (`actions/src/actions/merge/index.ts:393-447`).
- **Hosted feedback.** `release.published` maps feedback items to cohorts by path. Today every merged item is marked shipped (`app/.../webhooks.rs:144-151`).
- **Release schedules.** Hosted schedules gain a cohort dimension, enabling release trains per cohort. Today the key is `plan_release:{repo_id}:{scheduled_for}` (`app/crates/monochange_app_automation/src/scheduler.rs:431-436`).

## Pre-existing issues, fixed as part of this work (Phase 0a)

These bugs were confirmed in source on 2026-12-21.

1. **`post-merge-release` never publishes packages.** It runs `release-record`, `tag-release`, and `publish-release`, but never `publish-packages`, although its `published` output reads "Whether packages were published" (`actions/src/actions/post-merge-release/index.ts:236-259`, `actions/post-merge-release/action.yml:49-50`).
   - Add an opt-in `publish-packages` input.
   - Split the outputs into `release-published` and `packages-published`.
   - Keep `published` as a deprecated alias of `release-published`.
2. **`publish-packages` ignores its inputs.** The action declares `package`, `id`, `ref`, `format`, and `fail-if-missing`, but reads none of them (`actions/src/actions/publish-packages/index.ts:15-46`).
   - Forward `package`, `group`, and `ecosystem`, and implement `fail-if-missing`.
   - Pass `--from <ref>` when `ref` is set to something other than `HEAD`.
   - Remove `id` and `format`, or wire them up.
   - On the CLI side, add a `from` input to the `PublishPackages` step. Today it always reads the HEAD record (`crates/monochange/src/package_publish.rs:640`).
3. **`target-branch` passes an invalid flag.** `post-merge-release` appends `--branch` to `release-record` and `tag-release`, but neither accepts `branch` (`crates/monochange_core/src/lib.rs:5177-5179`).
   - Stop forwarding it.
   - Add an action test that validates generated arguments against the real CLI input list.
4. **The cut lookup reads only one page.** `find_active_cut_pull_request` requests `pulls?state=open&per_page=50` once (`crates/monochange_github/src/lib.rs:1716-1753`). Paginate it.

One more stale item is folded into L3: `ROOT_SECTION_ORDER` still lists the removed `deployments` table (`crates/monochange_config/src/format.rs:21-35`).

## Execution: PR stack

Each layer is one PR. Layers merge as soon as they are green, through the squash merge queue. A layer is based on `origin/main` when the layer below has already merged; otherwise it is based on the lower layer's branch and opened with `--base <lower-branch>`. Branches are named `feat/cohorts-<NN>-<slug>` (or `fix/` for 0a).

| Layer | Repo                | Scope                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| ----- | ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| L0    | monochange          | This plan.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| L1    | monochange          | 0a CLI fixes: paginate `find_active_cut_pull_request`; add a `from` input to `PublishPackages`.                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| A1    | actions             | 0a action fixes 1–3 above.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| L2    | monochange          | Groundwork, no behavior change. Add the cohort domain types to `monochange_core` (`DEFAULT_COHORT_ID`, cohort id validation, definition and pull-request override types, the `CrossCohortBumps` enum). Add the `ReleaseRecord.cohort` and `handoff_changesets` fields, with a schema bump and a no-op record migration (copy `release_record_0_11_to_0_12.rs`). Read **all** records in a release commit, not just the first. Thread an optional cohort filter through record discovery and `previous_release_versioning`. Key local caches by cohort. |
| L3    | monochange          | Config: parse and validate `[cohort.*]` and `[cohort.<id>.pull_requests]`; invariants 1–4, 6, and 7; the reserved ids. Formatter ordering (drop `deployments`). Schema regeneration. `monochange cohorts list`. Add the first two interim guards.                                                                                                                                                                                                                                                                                                      |
| L4    | monochange          | Planning: the `cohort` input on the steps and workflows; signal filtering; scoped deletion; invariant 5 at load time; `monochange change` auto-split; cohort-aware `affected-packages`; the cohort-prefixed record directory; per-cohort "nothing to release"; `{{ cohort }}` in templates and `when`; `--cohort all --dry-run`. Remove the first guard and add the cross-cohort guard.                                                                                                                                                                |
| L5    | monochange          | Release requests: the cohort head branch, title and commit-subject rules, `release:<cohort>` labels, cohort header in the PR body, `[cohort.<id>.pull_requests]` overrides (rolling), closing PRs for empty cohorts, hosted commit branches, `make_latest`/`latest`, and `cohort` in `tag-release` and publish JSON.                                                                                                                                                                                                                                   |
| L6    | monochange          | Cross-cohort bumps: `handoff`/`ignore`/`error`, generated hand-off changesets, dependency-constraint updates, and the `handoff_changesets` record field. Remove the cross-cohort guard.                                                                                                                                                                                                                                                                                                                                                                |
| L7    | monochange          | The dependency fence (PR body section plus the `publish readiness` check); prerelease-state sharding per cohort.                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| L8    | monochange          | Velocity: the cohort-meta fingerprint, regenerating only when affected, and `monochange cohorts affected --since`.                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| L9    | monochange          | Cohort-aware cuts: lookup, sticky behavior, banner, `/refresh --pull-request`, cut branch templates, carry-forward filter, and record-aware rolling cohorts. Remove the cut guard. Done.                                                                                                                                                                                                                                                                                                                                                               |
| L10   | monochange          | Coalesced sync across cohorts, with a tag-listing title and concurrency guidance in the workflow templates.                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| L11   | monochange (`app/`) | Hosted app: cohort-aware branch series and supersede checks, velocity per cohort, cut setup PRs per cohort, release schedules per cohort, feedback shipped mapping.                                                                                                                                                                                                                                                                                                                                                                                    |
| A2    | actions             | `cohort` inputs and outputs on `release-pr`, `post-merge-release`, `merge`, and `sync-release`; iteration over `monochange cohorts list`; `--pull-request` on `/refresh`.                                                                                                                                                                                                                                                                                                                                                                              |
| L12   | monochange          | The scenario matrix and mutation sweep (below). Add the cohort modules to the nightly mutation canary set (`scripts/mutation-testing.sh`, `.github/workflows/mutation-testing.yml`).                                                                                                                                                                                                                                                                                                                                                                   |
| L13   | monochange          | Docs: a "Release cohorts" guide, configuration reference (via `mdt`), `examples/release-cohorts/`, and the agent skill (`crates/monochange/skill`, `packages/monochange__skill`).                                                                                                                                                                                                                                                                                                                                                                      |

Dogfooding cohorts in this repository's own `monochange.toml` and release workflows changes how monochange itself ships. It is proposed separately after L13 and needs maintainer approval.

### Quality bar for every layer

- **Tests first.** Unit tests live in `__tests__/<module>_tests.rs` next to the module. Integration tests live in `crates/monochange_integration_tests`, with file fixtures under `fixtures/tests/` and Insta snapshots; follow the multiline JSON snapshot rule. Cover failure paths and error messages, not just happy paths.
- **Backwards compatibility.** Existing integration snapshots must not change, except for intentional additive fields. A workspace without `[cohort.*]` must produce identical output.
- **Mutation testing.** Run `cargo mutants --in-diff <layer.diff>` for every touched crate, with `-p <crate> --no-shuffle --timeout 300 --output mutants-report/<crate>`. Either kill every missed viable mutant with a test, or list it in the PR body as equivalent, with the reason. Keep cohort logic in dedicated modules (`cohort.rs`) so mutation runs stay focused.
- **Checks.** Run `devenv shell fix:all`, `lint:all`, `test:cargo`, `coverage:patch` (≥ 90%), and `monochange step validate`. Run `cargo xtask schema check` when schemas change, and `snapshot:update` so that no unreferenced snapshots remain.
- **Changesets.** Add precise developer-stream changesets naming the APIs and config. Run `monochange change classify` against the PR endpoints, and handle `breaking_changes` as `docs/agents/changeset-generation.md` describes.
- **Docs.** Update the reference docs and CLI help for any surface the layer adds.

### L12 scenario matrix

Each scenario is a fixture workspace with snapshots for `cohorts list`, `prepare-release --cohort … --dry-run --format json`, and the files written:

1. No cohorts. Identical to today, across rolling, cut, prerelease, and `version_source = "tag"`.
2. One named cohort plus `default`.
3. Three cohorts (backend Cargo, frontend npm, sdk group spanning Cargo and npm).
4. Groups inside cohorts, and a group-member mis-assignment error.
5. Mixed-cohort changeset rejected; `monochange change` auto-split.
6. Cross-cohort dependencies with `handoff`, `ignore`, and `error`, including a major bump that rewrites the dependency constraint.
7. Workspace-version inheritance and shared `versioned_files` violations.
8. Changelog path and named-output conflicts across cohorts.
9. Prerelease inside one cohort while another cohort releases stable; sharded prerelease state.
10. A cut cohort and a rolling cohort together; a second cut cut before the first one syncs; coalesced sync.
11. Fingerprint skip versus regenerate (changeset change, _W_ change, unrelated change).
12. `latest` resolution: primary owner, explicit flag, and the conflict error.
13. Sequential releases of two cohorts: the second plan ignores the first's consumed changesets and record.

## Backwards compatibility guarantee

Cohorts are strictly opt-in. A repository with no `[cohort.*]` table sees **no** change:

- the same release PR branch (`monochange/release/release`), title, labels, and body;
- the same record path (`.monochange/releases/<hash>/release.json`);
- the same changeset deletion, the same `prerelease-state.json` path, and the same cut and sync branches;
- the same CLI flags and JSON output. Optional `cohort` fields may be added, but nothing existing is removed or renamed;
- no `make_latest` parameter sent to GitHub.

The schema bump only adds optional fields, and older records migrate through a no-op edge.

## Decisions (2026-12-21)

1. **Name: `cohort`.** "Track" collides with Google Play and Shorebird `--track`. "Lane" collides with fastlane and the prerelease "release lane". "Train" collides with the iOS release train and train-scoped counters. "Stream" and "channel" are already taken.
2. **Changesets spanning cohorts are rejected.** The author splits the file, and `monochange change` does it automatically.
   - Alternative considered: rewrite in place. When a cohort releases, its release commit removes that cohort's targets from a multi-cohort changeset.
   - It was deferred for three reasons. Concurrent cohort PRs would edit the same file. Cut planning would need to understand partially consumed files. And one body would ship verbatim in two cohorts' notes.
   - It can return later as an opt-in (`[changesets] cross_cohort = "split_on_release"`).
3. **`cross_cohort_bumps` defaults to `handoff`.**
4. **One coalesced sync PR** for all cohorts.
5. **Unassigned owners fall into the implicit `default` cohort.** Adding cohorts is purely additive.
