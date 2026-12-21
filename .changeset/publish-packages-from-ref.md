---
monochange: feat
monochange_core: feat
monochange_schema: fix
---

# Add `--from` to `monochange publish packages`

`PublishPackages` now accepts an optional `from` git ref, defaulting to `HEAD`, and reads the release record from that commit when no prepared release is present. Before, `monochange publish packages` always read the release record at `HEAD`, so publishing a past release required checking out its release commit.

Before:

```bash
monochange publish packages --output .monochange/local/publish-result.json
```

After:

```bash
monochange publish packages --from <release commit> --output .monochange/local/publish-result.json
```

The step input is `from = "<ref>"` in `[[cli.<command>.steps]]` workflows. An unresolved ref fails with the same `could not resolve ref` error as other release-record lookups, and omitting `--from` keeps reading the record at `HEAD`.
