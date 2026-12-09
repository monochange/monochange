---
app: fix
---

# Preserve pagination cursor across admin table refreshes

Keeps the active page cursor in `@internal/app` when background data refreshes complete instead of jumping operators back to page one.
