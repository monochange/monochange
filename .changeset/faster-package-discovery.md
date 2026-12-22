---
monochange: fix
monochange_cargo: fix
---

# Discover packages faster in repositories with many Cargo workspaces

`monochange step discover --format json` takes about 40% less time in a repository with 190 nested Cargo workspaces, and `monochange versions` and `monochange preview` share part of the gain. Discovery used to check the order of the complete manifest list again for every workspace. It now checks once and gives each workspace only its own manifests.

The JSON report is written straight from the discovered packages instead of being copied in memory first. Its contents and key order stay the same.
