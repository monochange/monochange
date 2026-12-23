---
monochange: patch
---

# Scope the sticky cut status banner to one release cohort

The status banner of a frozen cut can now report only what matters to the cohort that owns the cut. With `[cohort.*]` configured, a merge that only touches another cohort no longer makes the cut look outdated.

For a cut of the `backend` cohort, after one backend merge and two frontend merges:

```md
<!-- before -->

**3 newer commits** (3 changesets) on `main` since this cut.

<!-- after -->

**1 newer commit** (1 changeset) on `main` since this cut.
```

The banner applies these rules when cohorts are configured:

- A commit counts once if it touches a path of one of the cohort's packages, or one of the changesets that the banner lists. Package paths follow `path`, `additional_paths`, and `ignored_paths`. A merge commit only counts for changes that none of its parents have.
- A changeset is listed if it was added or modified since the cut and its targets belong to the cohort. Changesets that an unsynced release already consumed stay hidden.
- Changesets are read from the source branch, not from the checkout, so local edits do not change the banner. A changeset that cannot be parsed there is an error, because its cohort is unknown.

This prepares cohort cuts and changes nothing yet: `strategy = "cut"` is still rejected in workspaces with `[cohort.*]`. Workspaces without cohorts keep the same banner, and `status_banner = false` still turns it off.
