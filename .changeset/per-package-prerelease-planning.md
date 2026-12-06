---
monochange: minor
monochange_changelog: minor
---

# Plan, apply, and release per-package and per-group prereleases alongside stable packages

Enables mixed prerelease and stable releases across a workspace when individual packages or version groups opt into prerelease mode via `.monochange/overrides.toml` or inline `prerelease` overrides in `monochange.toml`.

### Key behavior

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
