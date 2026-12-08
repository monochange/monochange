---
monochange_app: patch
monochange_extension: patch
---

# Bump serde_json to 1.0.157

Updates the app and extension lockfiles to serde_json 1.0.157, which fixes
RUSTSEC-2026-0650 (stack overflow parsing untrusted input) and
RUSTSEC-2026-0649 (RawValue validation bypass).
