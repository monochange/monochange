---
monochange: minor
monochange_hosting: minor
---

# Record the inputs of a cohort's release in its release pull request

The hidden marker at the end of a rolling cohort's release pull request now also holds two digests, so later automation can tell whether preparing the release again would read the same inputs:

```html
<!-- monochange:cohort-meta {"cohort":"backend","changesets":"v1:<sha256>","writes":"v1:<sha256>"} -->
```

- **`changesets`** covers the path and contents of every changeset the release was planned from.
- **`writes`** covers the monochange configuration, the cohort's prerelease state and release records, and every file the release may write, as they were before the release changed them. It also covers the versions and bumps behind the plan, and the unreleased upstream cohorts that the pull request lists.

The digests are the same in a dry run and a real run, and do not depend on the checkout's directory, its commit, or source files that the release does not write. To compare, preview the release request and read its marker:

```bash
monochange run release-pr --cohort backend --dry-run --format json --jq .release_request.body
```

`OpenReleaseRequest` still updates every pull request it is run for. It does not skip unchanged ones yet.

The marker only names the cohort, as before, when `max_body_chars` is too small for the digests, when a lockfile command changed a file other than a known lockfile, or when a prepared release artifact comes from an earlier version. Workspaces without `[cohort.*]` get the same release pull request as before.

In `monochange_hosting`, `parse_cohort_fingerprint` reads the digests of one cohort from a pull request body, and returns `None` if the last marker belongs to another cohort or has no supported digests. `build_cohort_change_request_with_fingerprint` and `render_cohort_metadata_with_fingerprint` write them. `CohortMetadata`, `parse_cohort_metadata`, and the existing builders are unchanged:

```rust
let opened = parse_cohort_fingerprint(&pull_request_body, &cohort);
let is_current = opened.is_some() && opened == parse_cohort_fingerprint(&preview_body, &cohort);
```
