---
monochange: patch
monochange_app: patch
---

# Keep unsynced versions in the next release cut

With `strategy = "cut"`, a second cut before the sync could require a version that its own commit did not contain, so builds of that commit failed. This happened with and without `[cohort.*]` tables.

For example, the first cut releases `worker` 1.1.0, and the second cut releases only `api`, which depends on `worker`:

```toml
# crates/api/Cargo.toml in the second cut
worker = { path = "../worker", version = "1.1.0" }

# crates/worker/Cargo.toml in the second cut, before
version = "1.0.0"

# after
version = "1.1.0"
```

`PrepareRelease` now writes the versions that earlier cuts published, and that the base branch does not have yet, into the manifests, `versioned_files`, and lockfiles of the new cut. `worker` is not released again: the release record, tags, publish targets, and release notes of the second cut name only `api`. The pull request lists the additional manifests under its changed files.

With release cohorts, a cut only adds the versions of its own cohort. Packages with `version_source = "tag"`, and prereleases with `write_manifests = false`, keep the version in their manifest.
