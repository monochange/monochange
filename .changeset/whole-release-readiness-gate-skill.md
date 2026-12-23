---
"@monochange/skill": fix
monochange: fix
---

# Show agents how to require a fully ready release

The bundled skill's `reference` topic now includes a copyable CI gate for a whole recorded release. Agents previously added a second package list, or checked only for `upstream_version_missing` and let failed registry lookups reach publish planning.

The gate stops the job unless the saved readiness report is ready as a whole:

```bash
jq -e '.status == "ready"' "$readiness" >/dev/null
```

Read the full example with `monochange skill read reference`.
