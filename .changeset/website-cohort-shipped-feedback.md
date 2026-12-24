---
monochange_app: website_fix
---

# Mark feedback as shipped only when its own release is out

If your repository has release cohorts, a release no longer marks feedback as shipped when the fix belongs to another cohort. People who voted for it hear about it once the release with the fix is published, with the right version and release notes.

- **Publish with the next monochange version:** its GitHub releases say which pull requests they contain. Releases from older versions still mark all merged feedback in the repository as shipped.
- **Add a changeset to each fix:** monochange.dev finds the release of a pull request through its changeset. Feedback fixed without one stays merged.

Nothing changes for repositories without cohorts.
