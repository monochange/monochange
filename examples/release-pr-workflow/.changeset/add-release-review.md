---
app: feat
---

# Expose health check endpoint on the application server

Adds a `GET /healthz` handler returning JSON readiness status so deployment health checks can verify the service before shifting traffic.
