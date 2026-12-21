# Release cohorts — proposed setup guide

> **Proposed.** Release cohort support may not exist in this build. Check support before editing:

```sh
monochange cohorts list --help
monochange step prepare-release --help
```

Confirm the first command succeeds and the second documents `--cohort`. If either check fails, stop and report that this CLI does not support release cohorts. Do not fall back to an unfiltered release: an unscoped release can include every pending change.

Declare each named cohort in `monochange.toml` with `members`, using package or group ids. Unassigned owners stay in the implicit `default` cohort; never declare `[cohort.default]`, `release`, or `all`. Use lowercase letters and digits separated by single hyphens or underscores.

```toml
[cohort.site]
members = ["web"]

[cohort.libraries]
members = ["public"] # group id, listed once
latest = false
cross_cohort_bumps = "error" # consuming cohort; default is "handoff"

[cohort.libraries.pull_requests]
strategy = "rolling"
```

- **Only `[cohort.<id>]` and `[cohort.<id>.pull_requests]` configure a cohort.** `[package.<id>.pull_requests]` and `[group.<id>.pull_requests]` are invalid cohort paths: they are ignored even if `validate` passes, so the effective config stays unchanged. This exact wrong path changes nothing:

  ```toml
  [package.app.pull_requests] # WRONG: invalid/ignored, not a cohort override
  strategy = "rolling"
  branch_prefix = "monochange/release-mobile"
  title = "chore(release): prepare app"
  ```

  `[source.pull_requests]` is global: changing it changes the default cohort and inherited behavior for the whole repository. Do not use it to change one cohort.
- **Inheritance:** `[cohort.<id>.pull_requests]` inherits `[source.pull_requests]` for omitted keys. `enabled`, `base`, `branch_prefix`, and `sync` stay global. Make no extra title, commit-subject, label, branch-prefix, or cut-template edits; leave the existing global settings and global cut template untouched unless a concrete collision below requires a cohort override. Do not change unrelated titles or branch settings that the request did not ask you to move.
- **Grouping:** keep each version group whole by listing its group id once. Never split a group across cohorts or list its members separately in another cohort.
- **Notes:** every changeset must resolve to owners in exactly one cohort. Split a mixed changeset into one note per cohort, even when both came from the same PR.
- **Strategy and branch collision:** `strategy = "cut"` freezes a cohort; `"rolling"` keeps updating it. When more than one cohort cuts, every cutting cohort's effective cut `branch_template` must include `{{ cohort }}` (for example `release/{{ cohort }}/{{ cut_id }}`). If the inherited `[source.pull_requests.cut].branch_template` lacks it, override `[cohort.<id>.pull_requests.cut].branch_template` on each cutting cohort so branches cannot collide.
- **Consuming dependency policy:** set `cross_cohort_bumps` on the consuming cohort: `"handoff"` (default) defers the dependency bump to its next PR, `"error"` blocks a change that requires a cross-cohort bump, and `"ignore"` skips it.
- **Latest:** GitHub Latest follows the `version_format = "primary"` owner, otherwise the `default` cohort. Set `latest = true` on at most one cohort and `latest = false` on the previous named holder; preserve the existing Latest unless asked to move it.

After all configuration and changeset edits are complete, verify with read-only previews; make no writes except the requested edits, and rerun the checks after any later edit. Run support probes before the first edit, then after the last edit run the whole-workspace validation once with the exact command (no `--format`):

```sh
monochange step validate
monochange cohorts list --format json
monochange step prepare-release --cohort all --dry-run --format json
monochange step prepare-release --cohort <id> --dry-run --format json
```

Compare each dry-run plan with its member ids and pending notes. Preview a named cohort by id, or `default` for unassigned owners. Preview `all` or both `default` and each named cohort when all previews succeed; when a cohort is expected to block a cross-cohort bump, preview `default`, that cohort, and the blocking cohort individually (for example `default`, `sdk`, and `runtime`). Use `--cohort all` only with `--dry-run`. Select one cohort for every mutating command, and never run a release command without a cohort.
