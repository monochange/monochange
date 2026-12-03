---
monochange_app: website_feature
---

# Bring your own AI model keys for GitHub Actions CI decisions

You can now connect your own AI provider API keys on monochange.dev so GitHub Actions workflows can request CI job decisions through the monochange GitHub App without storing provider secrets in every repository.

- **Account AI model keys (`/account`)** — Save encrypted API keys for OpenRouter, OpenCode Go, Ollama Cloud, or any HTTPS OpenAI-compatible endpoint. Keys are write-only (only the last four characters appear after saving), can be verified with a live **Test** check through the server proxy, and can be deleted at any time. The account page also lists every repository linked to your personal keys and lets you remove any link directly, even after losing organization access or when an installation is suspended.
- **Repository linking (`/dashboard`)** — Choose which of your saved personal keys powers each personal repository on your dashboard, or clear the selection when a personal repository should not use a key. Organization repositories show their organization key state and do not accept personal keys.
- **Organization keys (`/projects/:organization`)** — Organization owners and admins can configure a single active organization key for the organization's repositories. Personal model keys apply only to repositories owned by a user account, and organization repositories require an organization key.
- **GitHub Actions CI decision proxy (`POST /api/hosted_ci_decide`)** — A public leptoskit RPC operation (`hosted_ci_decide`, request body `{"request": ...}`) allowing workflows in repositories with the monochange GitHub App installed to authenticate with their GitHub Actions OIDC token (`aud = https://monochange.dev`) and request per-job run/skip decisions using the organization's key for organization repositories or the linked personal key for personal user repositories. Errors return `{"status", "error", "message"}`; upstream provider failures return HTTP 502 with fixed server-authored status messages (balance, rejected key, rate limit, or generic failure) and never forward raw provider response bodies.
