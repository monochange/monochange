---
monochange_hosting: minor
monochange: patch
monochange_forgejo: patch
monochange_gitea: patch
monochange_github: patch
monochange_gitlab: patch
---

# Preserve exact original length when shortening cohort release requests

Cohort release pull requests now report the true character count of the full body before shortening, so body-limit warnings and truncation metadata no longer carry an off-by-one error. Standard prepared release bodies reserve only their heading layout, keeping exact-fit requests complete and honoring body limits when truncation removes the heading.

`monochange_hosting::cohort` adds `build_prepared_cohort_change_request_with_fingerprint` for callers whose builder renders the standard prepared-release heading. Existing generic builders keep their worst-case reservation and custom layout, while the prepared-body builder budgets only the standard header overhead. Provider crates keep their interfaces and inherit the corrected prepared-body handling:

```rust
use monochange_hosting::cohort::build_prepared_cohort_change_request_with_fingerprint;

let request = build_prepared_cohort_change_request_with_fingerprint(
    &source,
    &cohort,
    &upstreams,
    None,
    |bounded| build_source_change_request(bounded, &manifest),
)?;
```
