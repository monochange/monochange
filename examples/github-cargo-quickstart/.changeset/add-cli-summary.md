---
cli: feat
core: fix
---

# Add JSON summary output to the workspace CLI

Adds `--format json` to `acme-cli summary` so CI jobs can parse workspace metrics directly, and fixes empty-input handling in `acme-core::summarize`.
