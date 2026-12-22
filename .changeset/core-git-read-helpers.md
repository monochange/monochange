---
monochange_core: minor
---

# Read many git objects with one process

`monochange_core::git::read_git_texts` reads any number of git objects through a single `git cat-file --batch` process. Results line up with the requests. An entry is `None` when the object is missing, is not UTF-8, or is larger than the limit.

```rust
use monochange_core::git::read_git_texts;

let objects = ["HEAD:Cargo.toml".to_string(), "HEAD:missing.toml".to_string()];
let texts = read_git_texts(root, &objects, 256 * 1024)?;

assert!(texts[0].is_some());
assert!(texts[1].is_none());
```

Two more helpers support the same work:

- `monochange_core::git::copy_git_index(root, destination)` copies the repository's index for use as `GIT_INDEX_FILE`. A following `git add` then reads only the files that changed.
- `monochange_core::sorted_manifests_under(sorted_manifests, workspace_root)` returns the part of a sorted manifest list that belongs to one workspace. Adapters that discover many workspaces can check the order of the list once and pass each workspace its own slice.
