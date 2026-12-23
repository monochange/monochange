---
monochange_graph: refactor
monochange: refactor
---

# Reduce the compiled size of release planning lookups

Release planning builds many lookup maps for packages, groups, planned versions, and file contents. Collecting each one into a `BTreeMap` compiles a separate merge sort at every call site, so both crates now use small shared helpers that add one entry at a time. This removes about 226 kB from the Linux `monochange` binary and leaves less code in programs that embed `monochange_graph`. Release plans, their order, and command output are unchanged, and there is nothing to migrate.
