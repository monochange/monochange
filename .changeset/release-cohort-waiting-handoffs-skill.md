---
"@monochange/skill": patch
---

# Tell agents to merge the sync before a dependent cohort needs the new version

The configuration skill now says that a handoff from a cohort with `strategy = "cut"` waits for the sync pull request. Until then, the dependent package releases without it and keeps the constraint it has.
