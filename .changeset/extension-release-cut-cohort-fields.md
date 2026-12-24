---
monochange_extension: refactor
---

# Name release cohorts in the shared release-cut models

`monochange_shared` adds two fields, which the extension compiles but doesn't read:

- `ReleaseCutSuggestion::cohorts` lists the release cohorts to choose from, and is empty when the repository has none.
- `ReleaseCutSetupResult::cohort` names the cohort that a setup pull request switches, and is `None` for the whole repository.

Both have serde defaults, so JSON without them still parses. The popup, options page, and background worker behave as before, and existing installations need no action.
