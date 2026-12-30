---
monochange_app: patch
---

# Add a guide for staging and production releases

The documentation has a new guide, [Deploy every merge to staging, and graduate releases to production](https://monochange.dev/book/guide/19-staging-and-production). It has three complete GitHub Actions workflows, the configuration for a release that only starts by hand, the GitHub settings to add, and a prompt for coding agents. The production workflow deploys a tag only when staging ran the same code.
