---
monochange_config: patch
---

# Reject misplaced `pull_requests` settings under packages and groups

Previously, `pull_requests` declared inline or as a nested table under `[package.<id>]` or `[group.<id>]` was silently ignored, so `monochange step validate` succeeded while the release pull request kept its defaults. Validation now fails and names the misplaced path and offending key, whether the table uses an unquoted or quoted id.

`[source.pull_requests]` applies to the whole repository and configures monochange's single release pull request, not an independent pull request per package or group. Remove `pull_requests` from the package or group table, or move settings that should apply repository-wide to `[source.pull_requests]`.

```toml
# before
[package.app]
path = "crates/app"

[package.app.pull_requests]
strategy = "rolling"
branch_prefix = "monochange/release-mobile"

# after
[source.pull_requests]
strategy = "rolling"
branch_prefix = "monochange/release-mobile"
```
