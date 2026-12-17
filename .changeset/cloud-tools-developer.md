---
monochange_app: feat
---

# Connect assistants to the Cloud API

The leptoskit Axum server exposes the scoped MCP endpoint at `/mcp` with OAuth discovery, S256 authorization codes and revocable bearer tokens. Set `MONOCHANGE_MCP_REDIRECT_URIS` to the exact HTTPS callbacks of approved public clients. Run `app/deploy/mcp-plugins.sh` to generate client bundles from the server inventory.
