---
monochange_app: website_fix
---

# Make monochange.dev pages, documentation, and embedded feedback load much faster

Pages across monochange.dev now load with significantly lower latency and smaller downloads on both first and repeat visits:

- Public pages, the changelog, and documentation chapters respond faster and transfer substantially fewer bytes, with instant revalidation on repeat visits.
- Critical web fonts, icons, and interactive scripts are smaller and load without blocking initial rendering.
- The embedded feedback widget and sign-in popup now load in a single request with much smaller payloads and pause background refreshes when their tab is hidden.
