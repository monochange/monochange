---
monochange_app: patch
---

# Explain that release pull request settings are repository-wide

The configuration guide and first-release setup walkthrough now state that `[source.pull_requests]` applies to the whole repository rather than an independent pull request per package or group. They also note that placing `pull_requests` under `[package.<id>]` or `[group.<id>]` fails validation.
