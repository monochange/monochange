---
monochange_app: patch
---

# Document cohort-scoped rolling release planning and preview cache semantics

Updates the workspace guides (`docs/src/guide/02-setup.md`, `docs/src/guide/04-configuration.md`, `docs/src/readme.md`) to document rolling cohort planning with `--cohort <id>` and `--cohort all --dry-run`, explicit `default` selection even when all owners are assigned, Invariant 5 single-cohort changesets with `monochange create` auto-splitting, the remaining interim guards for hosted writes (L5), cross-cohort bumps (L6), and cut strategies (L9), and the distinction between untouched durable workspace files versus gitignored `.monochange/local/` preview caches.
