---
monochange_app: patch
---

# Document what publish dry runs do for Python and Go

The ecosystem guide now says that dry runs and readiness checks only run `uv build` for Python packages, and only look the tag up with `git tag --list` for Go modules.
