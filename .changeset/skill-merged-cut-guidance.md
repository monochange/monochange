---
"@monochange/skill": patch
---

# Correct the advice for release jobs that share a concurrency group

The release workflow guidance said that a new frozen cut can overwrite one that is merged but not tagged yet. It now says that monochange skips the new cut until the tag exists, and why the cut and publish jobs should still share one concurrency group per cohort: the waiting run then releases its changes instead of being skipped, and older CLI versions do not have this check.
