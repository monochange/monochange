---
monochange_app: patch
---

# Guide to separate release pull requests with release cohorts

The new [release cohorts guide](https://monochange.dev/book/guide/18-release-cohorts) shows how to go from one release pull request to one for each part of a repository, such as a backend, a frontend, and SDKs. It starts with the smallest setup, follows one release from changeset to published, and covers dependencies between cohorts, frozen cuts, the `Latest` badge, the GitHub Actions workflow, existing repositories, and common errors.

The configuration reference now lists every `[cohort.<id>]` and `[cohort.<id>.pull_requests]` key with its default and what it inherits. The new [`release-cohorts` example](https://github.com/monochange/monochange/tree/main/examples/release-cohorts) has a complete workspace and workflow to copy.
