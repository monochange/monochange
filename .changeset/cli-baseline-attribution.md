---
monochange_app: fix
monochange_classification: fix
---

# Keep earlier CLI breaks in the release floor

Previously, `monochange change classify --format json` could blame a follow-up pull request for an option removed on the base branch. The same command now keeps the removal in `decision.release_floor` and flags uncertain attribution with `decision.review_required`. When the release commit is the base and the checkout matches the candidate, the removal also raises `decision.enforceable_minimum` to `major`, even if the library API stayed compatible.
