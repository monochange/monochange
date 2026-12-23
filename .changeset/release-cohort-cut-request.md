---
monochange: refactor
---

# Prepare release requests for cohort-owned frozen cuts

monochange can now build the pull request of a frozen release cut that belongs to one release cohort, as a step towards supporting `strategy = "cut"` together with `[cohort.*]`. You cannot use it yet: every release command and `monochange step validate` still reject that combination.

The request uses the cut branches that `monochange cohorts list` reports, and its body records the cohort and the commit the cut is frozen at. A `max_body_chars` that is too small for this information is an error, so only release notes are ever shortened. Rolling cohorts and cuts in workspaces without cohorts work as before, and there is nothing to migrate.
