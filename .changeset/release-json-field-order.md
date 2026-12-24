---
monochange: patch
---

# Keep the field order of `prepare-release --format json`

`monochange step prepare-release --format json` prints `command`, `dry_run`, and `version` first, in the same order as releases before `[cohort.*]` support. Cohort planning had sorted the fields alphabetically, also in workspaces without cohorts. The values did not change.
