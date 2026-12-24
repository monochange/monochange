---
monochange_hosting: fix
monochange_app: patch
---

# Describe `/refresh` correctly in the status banner of frozen releases

The banner of a frozen release pull request promised that `/refresh` cuts from the latest green commit, even with `source_commit = "head"`, which cuts from the newest commit whether its checks passed or not. The banner now names only the branch:

```text
before: comment `/refresh` to re-cut from the latest green commit on `main`.
after:  comment `/refresh` to re-cut from `main`.
```

What `/refresh` does has not changed. Open pull requests show the new text the next time a release run updates their banner. The [frozen release cuts guide](https://monochange.dev/book/guide/16-frozen-release-cuts) shows it too.
