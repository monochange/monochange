---
"@monochange/skill": patch
monochange: patch
monochange_app: patch
---

# Start release cohort setup from a working example

The release cohorts guide used to open with `strategy = "cut"`, which validation rejects for cohorts. It now opens with a complete rolling setup for a backend, a frontend, and an SDK group:

```toml
[group.sdk]
packages = ["sdk-js", "sdk-react"]
version_format = "primary"

[cohort.backend]
members = ["server"]

[cohort.frontend]
members = ["web"]

[cohort.sdk]
members = ["sdk"] # the group id, not its packages
```

Packages that no cohort lists stay in the `default` cohort. You do not need to repeat `strategy = "rolling"` or set `latest = true`: cohorts inherit `[source.pull_requests]`, and the `Latest` badge follows the `version_format = "primary"` owner.

The guide then gives the commands to check the setup without changing release files, including how to preview the other cohorts when a dependency blocks one:

```bash
monochange step validate
monochange cohorts list
monochange preview --cohort all --format json
```

It also explains that a repository on frozen release cuts cannot add cohorts yet, how pending cohorts differ from affected ones, and when `--refresh` works. The agent skill now routes requests for independent release tracks or separate release pull requests straight to this section.
