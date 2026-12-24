---
monochange: patch
---

# Hold cohort handoffs back until the sync brings the upstream version

When a cohort with `strategy = "cut"` releases a version that affects another cohort, the `.changeset/handoff-<hash>.md` file and the new version reach the base branch together, when the sync pull request is merged. The dependent cohort can release its own changes before that. It keeps the dependency constraints it has, so its release commit always resolves:

```toml
# crates/api/Cargo.toml, released while `sdk-core` 1.1.0 waits for the sync
[dependencies]
sdk-core = { path = "../sdk-core", version = "1.0.0" }
```

After the sync, the next release of the dependent cohort includes the handoff and raises the constraint. This is the same for rolling and cut cohorts. With `cross_cohort_bumps = "ignore"` there is no handoff, but a release still keeps its constraints until the new upstream version is on the base branch.

`monochange cohorts list` names the handoffs that wait, and preparing a release prints a warning for each one it leaves out:

```text
Handoffs waiting for the sync pull request (1)
  backend: .changeset/handoff-48972953cde4743b.md from v1.1.0
```

`cohorts list --format json` and `cohorts affected --format json` report them beside `cohorts`, sorted by cohort and path. The field is omitted when there are none:

```json
{
	"waiting_handoffs": [
		{
			"cohort": "backend",
			"path": ".changeset/handoff-48972953cde4743b.md",
			"release": "v1.1.0"
		}
	]
}
```

A handoff that a release record on the base branch already lists is never planned or listed again.
