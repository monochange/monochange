---
monochange: patch
---

# Cover every release cohort in one sync pull request

In a workspace with `[cohort.*]` tables, `SyncRelease` and `OpenSyncRequest` now describe and replay every published, unsynced release on the single sync branch. The pull request title and commit subject list one tag per release, oldest first:

```text
chore(release): sync api/v1.1.0, tool/v1.1.0 to main
```

`{{ cut_id }}`, `{{ tag }}`, and `{{ version }}` in `[source.pull_requests.sync].title` all render as that list. A title longer than 255 bytes keeps the first tags that fit and ends the list with `and N more`. The body and the text report always list each release with its tag, cohort, and commit.

The JSON report gains three optional fields. Existing fields, including `cut_id`, keep their meaning:

```json
{
	"releases": [
		{ "tag": "api/v1.1.0", "cohort": "backend", "commit": "63dbabc…" },
		{ "tag": "tool/v1.1.0", "cohort": "default", "commit": "5e2e067…" }
	],
	"created_handoff_changesets": [".changeset/handoff-8abab201812d4df7.md"],
	"updated_prerelease_states": [".monochange/prerelease-state/backend.json"]
}
```

The sync also replays what each cohort's release changed:

- Handoff changesets reach the base branch, unless another release already consumed them.
- Each cohort's prerelease state is written, or removed when its series ended.
- A release no longer bumps another cohort's inherited `[workspace.package].version`, and a cohort that inherits it no longer loses its own bump.
- Dependency constraints in another cohort's manifests change only when they exclude the new version.
- Constraints on another cohort's packages that a release raised in its own manifests reach the base branch, unless the base branch changed them since the cut.
- Prerelease notes that the release kept out of a changelog stay out of it.

Without `[cohort.*]` tables, the title, branch, commit, body, and report are unchanged.
