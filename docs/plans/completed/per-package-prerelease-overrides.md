# Per-package prerelease mode and `.monochange/overrides.toml`

## Problem statement

`monochange` already supports workspace-wide `[prerelease]` mode in `monochange.toml`, which switches every package and version group in the repository into prerelease mode at once.

In practice, teams frequently need **selective** prerelease mode:

1. **Incubating / never-released package**: a brand-new package is added to the repository (often inside an existing version group) and is not yet ready for stable consumption, while every other package must continue shipping normally.
2. **Pre-release testing on an already-released package**: a package already at `1.0.0` has breaking or experimental v2 work (`2.0.0-rc.1`, `2.0.0-rc.2`, or `2.0.0-alpha.1`) that early adopters should test without editing the canonical `monochange.toml` on `main`.
3. **Branch-scoped overrides**: a release or preview branch needs package-level or group-level prerelease overrides without mutating `monochange.toml` (avoiding merge conflicts when syncing with `main`).
4. **Grouped packages**: most packages ship together inside a `[group.<id>]`, and a branch override needs to put _one_ member of that group into prerelease mode without forcing a breaking bump on the rest of the stable group.

## Design decisions

### 1. Branch-level override file: `.monochange/overrides.toml`

`.monochange/overrides.toml` is an optional, committed TOML overlay inside `.monochange/` (only `.monochange/local/` is gitignored) that layers on top of `monochange.toml` without modifying it.

- Removing `.monochange/overrides.toml` (or removing a package/group entry from it) graduates the affected target back to its canonical `monochange.toml` behavior.
- Both `monochange.toml` (`[package.<id>]` / `[group.<id>]`) and `.monochange/overrides.toml` accept three forms of `prerelease`:
  - `prerelease = true` / `prerelease = false`
  - `prerelease = "rc"` (enables prerelease mode on the `"rc"` channel)
  - `[package.<id>.prerelease]` / `[group.<id>.prerelease]` table with fine-grained fields (`enabled`, `channel`, `numbering`, `start_number`, `branches`, `base`, `base_version`, `keep_changesets`, `changelog`, `release_notes`, `publish_packages`, `write_manifests`)
- A top-level `[prerelease]` table in `.monochange/overrides.toml` without an explicit `enabled` preserves the base `enabled` flag, allowing shared branch defaults (such as `start_number = 1` or `branches = ["next"]`) alongside per-package overrides without enabling workspace-wide prerelease mode.
- Resolution precedence (most specific first):
  1. `.monochange/overrides.toml` `[package.<id>]`
  2. `monochange.toml` `[package.<id>]`
  3. `.monochange/overrides.toml` `[group.<id>]`
  4. `monochange.toml` `[group.<id>]`
  5. `.monochange/overrides.toml` `[prerelease]`
  6. `monochange.toml` `[prerelease]`
- Validation rejects unknown package/group ids, invalid SemVer prerelease channels, empty branch patterns, and invalid `base` / `base_version` combinations.
- `.monochange/overrides.toml` is included in the prepared-release cache fingerprint.

### 2. Group detachment invariant

A group member `pkg` detaches from its group `G` during release planning if and only if its effective prerelease configuration is in a different release lane from `G` (`!effective(pkg).shares_release_lane(&effective(G))`):

- **One member overridden to prerelease (`G` stable, `pkg` in `rc`)**: `pkg` detaches into its own package release target (`pkg/v2.0.0-rc.1`, inheriting `tag` and `release` from `G` and avoiding primary tag collisions). `G` releases only its stable members (`core`, `cli`) with their own bump severity and changelog — a breaking change on `pkg` never forces a major bump on `G`.
- **Whole group overridden to prerelease (`[group.sdk] prerelease = "rc"`)**: all members stay attached and release together under `G`'s group target (`v2.0.0-rc.0`).
- **Single-member opt-out (`[group.sdk] prerelease = "rc"` + `[package.core] prerelease = false`)**: `core` detaches back into the stable lane while the remaining members prerelease together under `sdk`.
- **Different channels within a group (`[group.sdk] prerelease = "beta"` + `[package.exp] prerelease = "alpha"`)**: `exp` detaches onto its own `alpha` lane while `sdk` ships `beta`.
- **Graduation**: removing the package override immediately reattaches `pkg` to `G`; its stored `original_stable_version` restores its pre-prerelease baseline and all members synchronize in lockstep on the next stable release.

### 3. Never-released vs already-released packages

| Starting state                                                      | Recommended settings                                                            | Prerelease progression                                                           | Graduation                                                           |
| ------------------------------------------------------------------- | ------------------------------------------------------------------------------- | -------------------------------------------------------------------------------- | -------------------------------------------------------------------- |
| Already released `1.0.0`, breaking v2 work                          | `base = "planned"` (default), `channel = "rc"`, `start_number = 1`              | `2.0.0-rc.1` → `2.0.0-rc.2`                                                      | `2.0.0` (from `original_stable = 1.0.0`)                             |
| Never released `0.0.0`, heading for `0.1.0`                         | `base = "planned"`, `channel = "alpha"`, `start_number = 1` + `major` changeset | `0.1.0-alpha.1` → `0.1.0-alpha.2`                                                | `0.1.0`                                                              |
| Never released `0.1.0`, previewing `0.1.0`                          | `base = "current-stable"`, `channel = "alpha"`                                  | `0.1.0-alpha.0` → `0.1.0-alpha.1`                                                | `0.1.1` with preserved changesets (or `0.1.0` with explicit version) |
| Never released manifest already `0.1.0-alpha.0`                     | `base = "current-stable"`, `channel = "alpha"`                                  | `0.1.0-alpha.1` (reads manifest prerelease as `latest` when no state exists yet) | `0.1.0` / `0.1.1`                                                    |
| Never released tag-versioned (`initial_version = "0.1.0"`, no tags) | `base = "current-stable"`, `channel = "rc"`, `start_number = 1`                 | `0.1.0-rc.1` → `0.1.0-rc.2`                                                      | `0.1.1` (or `0.1.0`)                                                 |
| Never released `0.1.0` inside mature group `1.4.0`                  | `[package.exp.prerelease]` `channel = "alpha"`, `base = "current-stable"`       | `exp` ships `0.1.0-alpha.0` while group ships `1.4.1`                            | Rejoins group in lockstep at `1.5.0`                                 |

### 4. Mixed-mode invariants (avoiding footguns)

1. **No infinite CI loop in selective mode**: when workspace `[prerelease].enabled == false`, a prerelease target whose pending changesets are already covered on the same channel and planned stable version (and with no newly releasing upstream dependency) is skipped rather than re-bumped on every unrelated stable release or empty CI push.
2. **Per-changeset deletion & shared-changeset settlement**:
   - Changesets targeting only stable packages are deleted immediately on release.
   - Changesets targeting any prerelease package with `keep_changesets = true` are preserved on disk.
   - When a single changeset file targets both stable and prerelease packages (including direct `group: minor` changesets with a detached prerelease member), the already-released stable targets are recorded in `.monochange/prerelease-state.json` under `settled_changeset_targets` so they are never re-bumped on later runs while the file stays alive for the prerelease package.
3. **Dependency graph safety**:
   - Prerelease packages never propagate bumps into stable dependents and stable manifests are never synced to depend on prerelease versions (`2.0.0-rc.1`). A clear plan warning explains the withheld bump/sync.
   - Stable releases _do_ propagate into prerelease dependents and sync their dependency constraints normally.
   - Prerelease-to-prerelease dependencies propagate and sync normally.
4. **Per-target changelogs, release notes, publishing, tags, and hosted releases**:
   - Stable targets write changelog files, publish packages, move floating tags, and create normal GitHub/Gitea/Forgejo releases (`prerelease: false`).
   - Prerelease targets skip changelog file writes by default (`changelog = false`), emit delta hosted release notes (`release_notes = true`), skip publishing by default (`publish_packages = false`), skip floating tags, automatically mark GitHub/Gitea/Forgejo releases as `prerelease: true`, and pass `--tag <channel>` when publishing npm/pnpm prereleases.
5. **Partial and full graduation state cleanup**:
   - `.monochange/prerelease-state.json` tracks per-entry `channel` and `release_note_changesets` so switching channel on one package does not reset another package's counter or notes.
   - Graduating one package removes only its entry; graduating the last prerelease package deletes `.monochange/prerelease-state.json`.

## Affected crates and files

- `crates/monochange_core/src/lib.rs`: `PrereleaseConfiguration.start_number`, `PrereleaseOverride`, `PackageDefinition.prerelease`, `GroupDefinition.prerelease`, `WorkspaceConfiguration` resolution helpers, `is_prerelease_version`, `prerelease_dist_tag`.
- `crates/monochange_config/src/lib.rs`: `OVERRIDES_CONFIG_PATH`, `overrides_config_path`, `RawPrereleaseOverride`, `.monochange/overrides.toml` loading/merging, per-package/per-group validation, stale-state check via `has_any_prerelease_enabled()`.
- `crates/monochange/src/workspace_ops.rs`: mixed-mode discovery baseline/detachment/dependency isolation, settled-target filtering, selective prerelease pruning, per-target version application, dependency sync isolation, mixed changelogs/publications/changesets, partial & full state cleanup.
- `crates/monochange/src/release_artifacts.rs`: active group member filtering and package-owned release targets for detached group members.
- `crates/monochange/src/prepared_release_cache.rs`: include `.monochange/overrides.toml` in input fingerprint.
- `crates/monochange/src/release_branch_policy.rs` & `crates/monochange/src/cli_runtime.rs`: honor active selective prerelease `branches`.
- `crates/monochange_github/src/lib.rs`, `crates/monochange_gitea/src/lib.rs`, `crates/monochange_forgejo/src/lib.rs`: per-target `prerelease` flag for SemVer prerelease versions.
- `crates/monochange_publish/src/lib.rs`: `--tag <channel>` for npm/pnpm prerelease publishes.
- `crates/monochange/src/monochange.toml.template`: document per-package/per-group `prerelease` and `start_number`.
- `crates/monochange_integration_tests/tests/per_package_prerelease.rs` & `fixtures/tests/prerelease/per-package-*`: comprehensive scenario test suite.

## Open questions / follow-ups for review

1. **0-based vs 1-based default**: `start_number` defaults to `0` (`alpha.0`, `rc.0`) for backward compatibility with existing `[prerelease]` workflows, and can be set to `1` (`rc.1`, `alpha.1`). Should `1` become the default for a future major version, or stay `0` with `start_number = 1` opt-in?
2. **Validation during graduation PRs**: today `monochange check` rejects `.monochange/prerelease-state.json` when no prerelease mode is enabled anywhere. When a PR deletes `.monochange/overrides.toml` to graduate the _last_ prerelease package, `monochange check` on that PR will currently require either deleting the state file manually or teaching `check` to recognize a pending graduation (when `.monochange/prerelease-state.json` matches a prerelease manifest version on disk and changesets exist to graduate it). Worth deciding before shipping!
3. **Explicit "hold back / never release" mode**: if a team wants a package to not release _at all_ (not even as a prerelease tag), that is a distinct `release = false` / `frozen` override in `.monochange/overrides.toml` rather than prerelease mode, and `.monochange/overrides.toml` naturally gives a clean home for future per-branch overrides beyond `prerelease` (e.g., `publish`, `bump_ceiling`, `frozen`).
4. **JSON Schema & docs site**: run `cargo run -p xtask -- schema update` and update `docs/src/guide/04-configuration.md` once the final TOML shape is approved.
