---
monochange: feat
monochange_core: feat
monochange_schema: fix
---

# Add `--from` to `monochange publish packages`

`PublishPackages` now accepts an optional `from` git ref, defaulting to `HEAD`, and reads the release record from that commit when no prepared release is present. `from` selects release metadata only; it does not check out source. Historical refs remain available for read-only dry-run previews, while a real publish with an explicit `from` fails closed before contacting registries unless the current checkout is at the selected revision.

Before:

```bash
monochange publish packages --output .monochange/local/publish-result.json
```

After:

```bash
monochange publish packages --from <release commit> --output .monochange/local/publish-result.json
```

Check out the selected revision before a real publish that uses `from` explicitly. In workflow configuration steps, pass the input map:

```toml
[[cli.publish.steps]]
name = "publish packages"
type = "PublishPackages"
inputs = { from = "<release commit>" }
```

An unresolved ref fails with the same `could not resolve ref` error as other release-record lookups, and omitting `--from` keeps reading the record at `HEAD`.
