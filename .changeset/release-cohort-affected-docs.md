---
monochange_app: patch
---

# Document how CI can select the release cohorts that changed

The configuration guide now shows how to build a CI job matrix with `monochange cohorts affected --since <ref>`. It lists which changes affect which cohorts and what to pass after a force push, on a pull request branch, and on a branch's first push.
