---
"@monochange/skill": patch
monochange: minor
---

# Add `monochange cohorts affected` to rerun only the release requests that changed

`monochange cohorts affected --since <ref>` lists the release cohorts whose rolling release request is out of date, so CI can run one job for each of them instead of one for every cohort:

```bash
monochange cohorts affected --since "$BEFORE" --format json-min --jq .affected
# ["backend","sdk"]
```

A cohort is affected when:

- one of its changesets was added, edited, renamed, or removed, or moved to or from another cohort. A cohort that lost its last changeset is included, so `OpenReleaseRequest` can close its release request.
- its prerelease state or release record changed.
- a file its pending release writes changed: a manifest, changelog, versioned file, shared lockfile, or a dependency constraint in another cohort.
- another cohort's manifest changed the version or dependency that this cohort's release reads.
- the unreleased upstream changes that its release request lists changed, because a package or group it depends on in another cohort gained its first pending changeset or lost its last one.

Every cohort is affected when `monochange.toml` or `.monochange/overrides.toml` changed, when `<ref>` is not an ancestor of `HEAD`, or when the earlier version of a changeset cannot be parsed. Source changes without a changeset affect no cohort.

`--format json` lists the ids in `affected`, the resolved commit in `since`, and every cohort with the fields of `monochange cohorts list` plus `affected` and `reasons`. The command writes no files and makes no network requests. A ref that is missing from the clone, or the all-zero commit of a branch's first push, is an error that says what to pass instead.

Workspaces without `[cohort.*]` report the implicit `default` cohort. A `[cli.cohorts]` workflow in such a workspace still owns `monochange cohorts`. Cohorts with `strategy = "cut"` are rejected until planning supports them.
