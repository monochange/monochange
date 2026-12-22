---
monochange_app: patch
---

# Document per-cohort prerelease state and how to move existing state

The configuration guide now lists where each release cohort commits its prerelease state and gives the steps for splitting `.monochange/prerelease-state.json` when a repository adds, renames, or removes a cohort during an open prerelease series. The setup and `PrepareRelease` pages name `.monochange/prerelease-state/<cohort>.json` among the files to keep in git.
