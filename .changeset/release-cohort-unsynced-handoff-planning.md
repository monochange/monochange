---
monochange: patch
---

# Plan consuming cohorts from unsynced frozen release handoffs

Consuming release cohorts (named or implicit `default`, including rolling cohorts with no working-tree changesets) now read canonical generated `.changeset/handoff-<hash>.md` blobs directly from unsynced published frozen release commits before those cuts sync back to `main`.

- **Strict canonical blob validation:** Unsynced handoff entries are checked for safe canonical `.changeset/handoff-<16 lowercase hex>.md` paths, read as exact regular file blobs at the recorded release commit (rejecting symlinks, trees, and missing or non-UTF-8 blobs), verified against the canonical handoff generator and content hash, and parsed through the workspace changeset context.
- **Deduplication and durable consumption:** Identical disk and recorded copies are deduplicated while conflicting contents fail clearly. Handoffs already recorded in `deleted_changesets` of unsynced releases or durable `.monochange/releases/*/release.json` records on `main` are excluded so a consuming release cannot plan the same handoff twice. Consumed virtual paths are recorded durably in `deleted_changesets` without creating or deleting nonexistent files on disk, while prerelease `keep_changesets` retention and no-cohort behavior are preserved.
- **Fingerprints and tracked-path filtering:** `cohort_fingerprint` covers proven virtual handoffs alongside on-disk changesets (producing identical `changesets` digests pre- and post-sync while keeping strict disk file checks), and `tracked_release_pull_request_paths` excludes nonexistent untracked virtual deletions while keeping real git-tracked deleted files stageable.
