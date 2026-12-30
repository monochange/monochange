---
monochange: fix
---

# Never repeat a build number across frozen release cuts

With `[source.pull_requests] strategy = "cut"`, a `file` counter such as an Android `versionCode` or an iOS build number was stamped on the frozen release branch only. `main` kept the old value, and two things followed:

- `monochange step sync-release` brought versions, changelogs, and release records back to `main`, but not the counter files.
- A second release received the build number of the first one, whether it was cut before or after the sync. Google Play and App Store Connect refuse a build number that was already uploaded.

Planning now continues from the counters recorded in published releases that `main` doesn't hold yet, and `sync-release` writes those counters to `main` in the `semantic_pr`, `merge_pr`, and `bookkeeping_only` modes. The JSON report lists the files it wrote:

```json
{
	"updated_counters": ["build.json"]
}
```

A counter with `reset = "never"` keeps the highest value it has reached, and one with `reset = "version"` follows the newest release. No configuration changes are needed. If your counter files on `main` are already behind, correct them once by hand, because releases that were synced before this version are not read again.
