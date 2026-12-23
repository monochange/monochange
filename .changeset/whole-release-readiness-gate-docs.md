---
monochange_app: patch
---

# Document a CI gate for the whole release

The publish rate-limit guide now has a short Bash gate that stops a CI job unless every package in the recorded release is ready. It explains why the job must check the top-level `status` and why it needs no second package list.
