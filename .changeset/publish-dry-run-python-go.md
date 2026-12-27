---
monochange: fix
monochange_publish: fix
---

# Stop publish dry runs from uploading Python packages and tagging Go modules

`monochange publish packages --dry-run` and `monochange publish readiness` ran the real publish command for packages on PyPI and Go modules, then reported them as planned. With working PyPI credentials that uploaded the release. For a Go module it created the git tag locally, and a later real publish from the same clone then failed because the tag already existed.

Both commands now publish nothing for these packages. The `command` field of the JSON report shows what they run instead:

```text
# before
sh -c uv build --out-dir dist && uv publish --trusted-publishing always dist/*
git tag api/v1.2.3

# after
sh -c uv build --out-dir dist
git tag --list api/v1.2.3
```

If you ran either command in a repository with Python packages or Go modules, check PyPI for a version you didn't mean to release, and `git tag --list` for tags you didn't create.
