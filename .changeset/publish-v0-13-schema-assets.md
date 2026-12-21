---
monochange_app: patch
---

# Publish v0.13 schema assets and reference entries

Publishes the frozen `v0.13` JSON Schema assets under `docs/src/schemas/` (`monochange.v0.13.schema.json`, `overrides.v0.13.schema.json`, and `release-record.v0.13.schema.json`), updates the moving `release-record.schema.json` alias to include the optional `cohort` and `handoff_changesets` release-record properties, and lists the new `v0.13` URLs in `docs/src/reference/schemas.md`.

All previously published `v0.12` schema assets (`monochange.v0.12.schema.json`, `overrides.v0.12.schema.json`, and `release-record.v0.12.schema.json`) remain published and unmodified so existing non-cohort workspaces and `v0.12` readers continue validating against their pinned schema URLs.
