---
monochange_app: patch
---

# Document how CI can select the release cohorts that changed

The configuration guide now shows how to build a CI job matrix with `monochange cohorts affected --since <ref>`. It has a script to copy that also handles a branch's first push and scheduled runs, and lists which changes affect which cohorts and what to pass after a force push or on a pull request branch.
