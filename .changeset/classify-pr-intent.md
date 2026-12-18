---
monochange: minor
---

# Find breaking changes that need a changeset

Run `monochange change classify --base origin/main --format json | jq '.breaking_changes'` to see which packages need a major changeset, a stronger declaration or human review. Previously, `jq '.packages[] | {decision, existing_changesets}'` left that comparison to the caller.

Markdown and text reports give the next step for each break. The MCP tool exposes the same entries under `report.breaking_changes`. An explicit `--head` now reads attached changesets from that revision even when a different branch is checked out. Classification remains informational.
