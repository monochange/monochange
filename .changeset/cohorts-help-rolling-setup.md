---
"@monochange/skill": patch
monochange: patch
monochange_app: patch
---

# Lead `monochange cohorts --help` with a rolling setup

The help text used to recommend a `[cohort.<id>.pull_requests.cut]` branch template, which validation rejects. It now shows a setup that works:

```toml
[cohort.backend]
members = ["server"]

[cohort.frontend]
members = ["web"]
```

Packages and groups that no cohort lists stay in the built-in `default` cohort. The help then gives the commands to run after your last edit, before you prepare a release:

```bash
monochange step validate
monochange cohorts list --format json
monochange preview --cohort all --format json
```

`monochange step validate` has no `--format` option, which the help and the release cohorts guide now say. The help still covers inherited pull request settings and `cross_cohort_bumps`, and states that cohorts do not support `strategy = "cut"` yet.
