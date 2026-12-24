---
monochange: patch
monochange_app: patch
---

# Sync the versioned files of a released group

With `strategy = "cut"`, the sync pull request left the files in `[group.<id>].versioned_files` at their old version, while the manifests of the group moved on. This happened with and without `[cohort.*]` tables.

```toml
[group.sdk]
packages = ["sdk-core", "sdk-js"]
versioned_files = [
	{ path = "docs/install.md", regex = 'sdk@(?<version>\d+\.\d+\.\d+)' },
]
```

`SyncRelease` and `OpenSyncRequest` now update these files to the published version of the group, together with the manifests of its members. The files stay as they are when the base branch already has a newer version of a member, when the versions of the group only live in tags, and with `sync.mode = "bookkeeping_only"`.

The sync also renders `value_template` entries with the values and the date of the published release, for packages and groups. Before, a template such as `{{ identity }}+{{ build }}` on a package stopped the sync with an "unresolved" error.
