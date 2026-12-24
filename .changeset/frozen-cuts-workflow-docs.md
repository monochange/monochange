---
monochange_app: patch
---

# Correct the GitHub Actions workflow in the frozen release cuts guide

The workflow in the guide could not open a cut, because it opened the release pull request without preparing a release first. If you copied it, replace it with the [new version](https://monochange.dev/book/guide/16-frozen-release-cuts), which calls one command that prepares, commits, and opens the release:

```toml
[source.pull_requests.cut]
source_commit = "head"

[cli.release-pr]
inputs = [
	{ name = "refresh", type = "boolean", default = false },
	{ name = "from", type = "string" },
]
steps = [
	{ type = "PrepareRelease", inputs = ["refresh", "from"] },
	{ type = "CommitRelease", inputs = ["refresh"] },
	{ type = "OpenReleaseRequest", inputs = ["refresh"] },
]
```

Set `source_commit = "head"` when the job runs on every push. The running job is a pending check on the pushed commit, so `"latest_green"` skips that commit and misses its changeset.

The guide also explains which jobs need a shared concurrency group. With GitHub's default settings, a waiting publish job is cancelled when a third job joins its group, even with `cancel-in-progress: false`. Add `queue: max` to keep it:

```yaml
concurrency:
  group: release
  queue: max
```

A new section describes the sync pull request, which covers the published cuts of every release cohort and lists their tags in its title.
