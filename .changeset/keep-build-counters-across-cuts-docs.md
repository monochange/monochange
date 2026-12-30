---
monochange_app: patch
---

# Explain what happens to build numbers in a frozen release cut

The [frozen release cuts](https://monochange.dev/book/guide/16-frozen-release-cuts) guide now says that a `file` counter, such as an Android `versionCode`, continues from the published release even when `main` doesn't have it yet, and that the sync pull request brings the counter file up to date. The [counter files](https://monochange.dev/book/guide/04-configuration#counter-files) section of the configuration guide says the same.
