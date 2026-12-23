---
monochange: patch
---

# Seed cut-owner manifest baselines from their own cohort strategy

Release planning now resolves git-tag version seeding from each package or group owner's cohort instead of the global `[source.pull_requests]` strategy. A newer published tag can advance a manifest-based owner in a cut cohort even when another cohort, including the selected rolling cohort, is being prepared, while a rolling cohort override under a global cut is no longer advanced by inherited cut behavior or unrelated tags.

```toml
[source.pull_requests]
strategy = "rolling"

[cohort.backend]
members = ["api"]

[cohort.backend.pull_requests]
strategy = "cut"
```

Tag-sourced packages (`version_source = "tag"` or tag-versioned ecosystems such as Go) still seed regardless of cohort strategy, with configured initial versions when no matching tag exists. Existing versions are never downgraded, tag-disabled owners stay unchanged, owner tag formats are preserved, and workspaces without `[cohort.*]` or with all rolling cohorts keep their prior behavior.
