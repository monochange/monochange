---
monochange: minor
monochange_hosting: minor
---

# Record the inputs of a cohort's release in its release pull request

The hidden marker at the end of a rolling cohort's release pull request now also holds two digests, so later automation can tell whether preparing the release again would use the same recorded inputs:

```html
<!-- monochange:cohort-meta {"cohort":"backend","changesets":"v1:<sha256>","writes":"v1:<sha256>"} -->
```

- **`changesets`** covers the path and contents of every changeset the release was planned from.
- **`writes`** covers the monochange configuration, the cohort's prerelease state and release records, and every file the release may write, as they were before the release changed them. It also covers the versions and bumps behind the plan, and the unreleased upstream cohorts that the pull request lists.

A dry run and a real run of the same release record the same digests, whatever the checkout's directory. Commit ids and the contents of source files that the release does not write are not recorded themselves. They can still change `writes` through a bump: preparing a release compares source code, so a source-only change that raises a pending bump changes the digest. To compare, preview the release request and read its marker:

```bash
monochange run release-pr --cohort backend --dry-run --format json --jq .release_request.body
```

`OpenReleaseRequest` still updates every pull request it is run for. It does not skip unchanged ones yet.

The marker only names the cohort, as before, when the digests could not cover every input or do not fit:

- an input cannot be read, is reached through a symbolic link, is not a regular file, or is outside the workspace. An input that does not exist is recorded as missing.
- a lockfile command changed a file other than a known lockfile.
- a prepared release artifact comes from an earlier version.
- `max_body_chars` is too small for the digests.

Workspaces without `[cohort.*]` get the same release pull request as before.

In `monochange_hosting`, `parse_cohort_fingerprint` reads the digests of one cohort from a pull request body, and returns `None` if the last marker belongs to another cohort or has no supported digests. `build_cohort_change_request_with_fingerprint` and `render_cohort_metadata_with_fingerprint` write them. `CohortMetadata`, `parse_cohort_metadata`, and the existing builders are unchanged:

```rust
let opened = parse_cohort_fingerprint(&pull_request_body, &cohort);
let has_same_inputs =
	opened.is_some() && opened == parse_cohort_fingerprint(&preview_body, &cohort);
```

Equal digests only mean that the recorded inputs are the same. They do not mean that updating the pull request can be skipped: it may have conflicts, have to be up to date with its base, or have been edited since, and the digests leave out dates, provider metadata, environment variables, and the monochange version.
