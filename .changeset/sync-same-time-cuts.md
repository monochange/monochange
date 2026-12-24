---
monochange: fix
---

# Sync frozen releases from the same day in version order

When several frozen releases had the same creation time, `sync-release` sorted them by the text of their tags. `v1.10.0` came before `v1.9.0`, so the sync pull request was named after `v1.9.0` and the changelog showed 1.9.0 above 1.10.0.

This affects repositories that set `MONOCHANGE_RELEASE_DATE` to a day and release twice on that day. Such releases are now sorted by version. Releases with different creation times keep their order.
