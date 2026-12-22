---
monochange: fix
---

# Stop readiness artifacts from planning every package

`monochange step plan-publish-rate-limits --readiness <path>` planned every package when the artifact approved none of them. A pipeline that publishes the planned batches could then publish packages that readiness had blocked. `--package` did not prevent this, and `--all` widened the plan to every configured package.

The command now fails when every selected package is blocked in the artifact or in the fresh check:

```text
error[config.invalid]: no selected package is ready to publish in both the readiness artifact and the current check; run `monochange publish readiness --from HEAD --output <PATH>` and resolve its findings first
```

When the release publishes none of the selected packages, the plan is empty and the command succeeds. Plans without `--readiness` still cover every package by default.
