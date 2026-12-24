---
monochange_app: website_fix
---

# Get a working release workflow from the frozen cuts setup

The setup pull request for frozen release cuts now adds a workflow that can open, refresh, and release a cut. Your first cut opens without a manual run and contains your newest changes, and publishing works with GitHub's default repository settings for auto-merge. If your configuration has settings that would get in the way, the description says how to change them.

The prompt for coding agents contains the same workflow. For a repository with release cohorts, the pull request and the prompt say exactly what to change in your existing release workflow.

If you merged an earlier setup pull request, replace its workflow with the [current version](https://github.com/monochange/monochange/blob/main/examples/frozen-release-cuts/.github/workflows/release-cut.yml).
