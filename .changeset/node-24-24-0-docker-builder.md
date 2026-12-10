---
monochange_app: patch
---

# Build the website image with Node.js 24.24.0

The website image builder downloads Node.js to run the leptoskit tooling plugin. Node.js 24.22.2 is in the range covered by the December 9, 2026 security releases, including the high-severity HTTP/2 and TLS fixes. The builder now fetches 24.24.0 and checks the archive against the official SHASUMS256 digest before extracting it. The published runtime image still ships only the Rust server.

Rebuild the image so the site tooling plugin runs on the patched Node.js release.
