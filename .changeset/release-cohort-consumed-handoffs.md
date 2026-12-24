---
monochange: patch
---

# Leave released handoffs out of pending cohort changesets

`monochange cohorts list` and `monochange cohorts affected` no longer count a handoff changeset that a release on the base branch already released. Release requests no longer name its cohort as an upstream with unreleased changes.

This happened when a release request stayed open while the sync pull request merged. The sync added `.changeset/handoff-<hash>.md` to the base branch, and the release request that had already used it could not remove it. Planning ignored the file, but the report still listed it as pending:

```json
{
	"id": "frontend",
	"pending_changesets": {
		"count": 1,
		"paths": [".changeset/handoff-8fcf5afb290be455.md"]
	}
}
```

The file itself stays in `.changeset/` until you delete it.
