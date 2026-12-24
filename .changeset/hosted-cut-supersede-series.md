---
monochange_app: fix
---

# Keep hosted cut refreshes within one release cohort

A hosted `/refresh` could comment on and close another cohort's release PR, because the app compared only the part of the head branch before `/release/`. It now closes the older PR only when both PRs belong to the same series:

- **Head branch:** everything before the cut id must match. A refresh of `monochange/release/backend/v1.5.0` can replace `monochange/release/backend/v1.4.0`, but not `monochange/release/sdk/v1.4.0` or `monochange/release/v1.4.0`.
- **Base branch:** both must be frozen cut branches with the same root, such as `release/`. Later segments can change, so templates like `release/{{ major }}.x/{{ cut_id }}` keep working.
- **Cut metadata:** if both PR bodies have readable metadata, it must name the same cohort. PRs without metadata and release notes that quote a monochange marker still refresh.

The app now checks the older PR before it creates or updates the replacement, so a rejected refresh no longer leaves two open cut PRs. The branches pushed by the earlier release commit step stay in place. An older PR that is already closed or merged no longer gets a "Superseded" comment.
