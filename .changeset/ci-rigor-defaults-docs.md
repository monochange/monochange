---
monochange_app: patch
---

# Document `[ci]` rigor, default-skip jobs, and `migrate ci-config`

The embedded configuration book and published `monochange.schema.json` now document the redesigned `[ci]` gatekeeper configuration, including the `default` and `rigor` reference tables (missing model verdicts falling back to the graph at every rigor, `strict`/`pedantic` preventing model vetoes on unowned files, and `pedantic` running jobs on unowned ignored edits such as README or changeset-only PRs), per-default GitHub Actions `if:` snippets, `--on-error run-all` behaviour for default-skip jobs, and the legacy-key migration table for `monochange migrate ci-config`.
