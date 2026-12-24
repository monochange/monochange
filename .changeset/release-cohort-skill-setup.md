---
"@monochange/skill": patch
monochange: patch
---

# Teach the agent skill to set up release cohorts and fix its frozen cut example

`monochange skill read release-workflows` now tells an agent when separate release pull requests are worth it, how to set them up step by step, what to check afterwards, and which GitHub Actions jobs need a shared concurrency group. `monochange skill read configuration` lists every cohort key with its default.

The frozen cut example set `branch_prefix` under `[source.pull_requests.cut]`, where that key does not exist. If you copied it, use `branch_template`:

```toml
# before
[source.pull_requests.cut]
branch_prefix = "release"

# after
[source.pull_requests.cut]
branch_template = "release/{{ cut_id }}"
```

The example now also includes the release command and the `[source.releases].branches` setting that cuts need.
