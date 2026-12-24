---
monochange: patch
monochange_app: fix
---

# Never overwrite a merged frozen release that is not tagged yet

With `strategy = "cut"`, a release run that started between the merge of a cut pull request and `tag-release` planned the same version again. It force-pushed the frozen `release/<cut_id>` branch back to `main`, which removed the merged release commit from it, and opened a second pull request. This affected repositories with and without release cohorts.

`PrepareRelease` now looks for release records on the cohort's frozen branches of `origin` before it changes anything. `CommitRelease` with the hosted backend and `OpenReleaseRequest` check again before they write.

- **Scheduled and push-triggered runs** skip the release, exit with code 0, and print a warning. JSON output has a new `untagged_cut` object with `branch`, `commit`, `cohort`, `tags`, and `next_command`.
- **Runs with `--refresh` or `--from`** fail with the same message.
- **Separate processes** behave the same: without a prepared release, `monochange step commit-release` and `monochange step open-release-request` skip the merged release too, instead of failing because `PrepareRelease` did not run. A skipped `PrepareRelease` discards the prepared release that an earlier run saved.

To continue, tag and publish the merged release:

```bash
monochange step tag-release --from <release-commit>
```

To drop it instead, delete its frozen branch on `origin`. A frozen branch without a release, left by a closed pull request, is still reused.

- **Pushes are atomic:** the local backend pushes the frozen branch and the head branch together, and only if both are still at the commits it checked. A merge during the run makes the push fail, and neither branch changes.
- **`origin` must be readable:** a real run fails if it cannot read `origin`, or if a release is tagged there but the checkout does not have the tag. Use `fetch-depth: 0`. In GitHub Actions, git can use `GITHUB_TOKEN` to read `origin`, so hosted workflows can keep `persist-credentials: false`. Cohorts with rolling releases need no extra request.
- **Hosted app:** it now refuses to replace a frozen branch that contains the merged release, also for older CLI versions.
