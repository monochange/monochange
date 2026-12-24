---
monochange_app: patch
---

# Explain when a dependent cohort can release after a frozen cut

The [release cohorts guide](https://monochange.dev/book/guide/18-release-cohorts) and the [frozen cuts guide](https://monochange.dev/book/guide/16-frozen-release-cuts) now say that a handoff changeset and the new version reach the base branch together, with the sync pull request. They show how `monochange cohorts list` names the handoffs that wait, and which of your own dependency constraints the sync keeps.
