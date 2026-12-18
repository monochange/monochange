---
monochange_classification: major
---

# Reconcile breaking changes with pull request declarations

> Schema 0.5 adds a required `breaking_changes` array. Update strict validators to `classification.v0.5.schema.json` for 0.5 reports and keep the previous schema for saved 0.4 reports.

Rust consumers can replace manual joins between `report.packages`, findings and changesets with `report.breaking_changes()`. Each entry provides the package, status, strongest declaration and finding IDs. The accessor also works on older deserialized reports. Existing Rust struct literals remain valid.

```sh
monochange change classify --base origin/main --format json |
  jq '.breaking_changes[] | {package_id, status, finding_ids}'
```

The schema version follows the crate's pre-1.0 release policy. A major changeset advances the minor version from 0.4 to 0.5.
