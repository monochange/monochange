---
monochange_app: website_fix
---

# Get a working release workflow from the frozen cuts setup

The setup pull request for frozen release cuts now adds a workflow that can open, refresh, and release a cut. Its description lists the repository settings to change before you merge, such as allowing auto-merge.

The prompt for coding agents contains the same workflow. For a repository with release cohorts, the pull request and the prompt say exactly what to change in your existing release workflow.

If you merged an earlier setup pull request, replace its workflow with the [current version](https://github.com/monochange/monochange/blob/main/examples/frozen-release-cuts/.github/workflows/release-cut.yml).
