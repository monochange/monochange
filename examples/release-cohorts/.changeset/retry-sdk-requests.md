---
sdk-js: feat
sdk-rust: feat
---

# Retry failed SDK requests up to three times

Both SDKs now retry a request after a network error or a `503` response, with a growing delay between attempts.
