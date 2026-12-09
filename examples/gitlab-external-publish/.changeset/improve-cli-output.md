---
cli: feat
---

# Emit structured exit codes from the platform CLI

Returns exit code `2` for invalid flags and `1` for runtime errors so GitLab CI pipelines can distinguish usage mistakes from transient failures.
