---
monochange_hosting: minor
---

# Name frozen cut branches and metadata per release cohort

Provider integrations can now give each release cohort its own frozen cut branches and record the owner in the cut metadata, so two cohorts that cut the same version no longer share a branch. The monochange commands do not use this yet: `strategy = "cut"` is still rejected in workspaces with `[cohort.*]`.

`resolve_cohort_cut_branches` takes the cohort's effective settings and its own manifest. `{{ cohort }}` in `cut.branch_template` renders as the cohort id:

```rust
use monochange_core::cohort::CohortSelector;
use monochange_hosting::cut::resolve_cohort_cut_branches;

let cohort = CohortSelector::named("backend")?;
let branches = resolve_cohort_cut_branches(&source, &manifest, &cohort)?;

// With branch_template = "release/{{ cohort }}/{{ cut_id }}"
assert_eq!(branches.cut_base_branch, "release/backend/v1.4.0");
assert_eq!(branches.head_branch, "monochange/release/backend/v1.4.0");
```

A named cohort's head branch is always `{branch_prefix}/{cohort}/{cut_id}`. The function returns an error for unsupported placeholders, invalid Git branch names, and branches that cannot exist next to each other.

`CohortCutMetadata` adds `"cohort": "backend"` to the cut metadata JSON of named cohorts. Write it with `render_cohort_cut_metadata_comment` and read it with `parse_cohort_cut_metadata_comment(body, branch_prefix, cohorts)`, where `cohorts` lists the owners you accept. The parser returns `None` when the body has no cut metadata. It returns an error for duplicate or incomplete blocks, invalid or unexpected cohorts, and blocks whose head branch or release cohort marker belongs to another cohort.

`resolve_cut_branches`, `CutMetadata`, and `parse_cut_metadata_comment` are unchanged. Metadata without `cohort` belongs to the `default` cohort, which writes the same JSON as before. `parse_cut_metadata_comment` ignores `cohort`, so use the new parser wherever a workspace can have named cohorts.
