---
monochange_changelog: fix
---

# Keep the notes of a group that has no changelog

The text of a changeset that targets a group was lost, without a warning, when the group had no `changelog`. Its members' changelogs said only that no package-specific changes were recorded.

The members' changelogs now contain the text:

```toml
[package.core]
path = "crates/core"
changelog = "crates/core/changelog.md"

[group.sdk]
packages = ["core"]
# no `changelog`, so notes for `sdk` go to `crates/core/changelog.md`
```

A group with a `changelog` behaves as before: the text appears there and not in the members' changelogs. Notes that earlier releases left out are not added.
