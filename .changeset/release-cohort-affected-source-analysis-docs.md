---
"@monochange/skill": patch
monochange_app: patch
---

# Explain when to release every cohort instead of the affected ones

The configuration guide now says that `monochange cohorts affected` does not analyze source code. If you rely on source analysis instead of changesets to raise bumps, build the CI matrix from `monochange cohorts list`.
