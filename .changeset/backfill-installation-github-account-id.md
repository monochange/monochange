---
monochange_app: patch
---

# Reconcile legacy installation account IDs on resync and harden org binding

Existing GitHub App installations recorded before `installations.github_account_id` existed kept `NULL` in that column, causing `POST /api/hosted_ci_decide` to reject their GitHub Actions OIDC requests with `403 repository_not_installed` until an installation webhook arrived.

This change reconciles missing account IDs live against GitHub during dashboard resyncs and hardens installation-to-organisation binding without altering the CI-decide request path:

- **Dashboard reconciliation (`link_legacy_installations`)**: Visits any accessible installation missing either `organization_id` or `github_account_id` (capped at 20 GitHub lookups per request, with no retries and non-blocking error handling). A `200` from `GET /app/installations/{id}` fills `NULL` `github_account_id` through `link_installation_organization`, while a `404` or other failure leaves the row unchanged and `NULL` so revoked or uninstalled installations continue to fail closed.
- **Refuse conflicting links (`link_installation_organization`)**: Returns `LinkInstallationOutcome::AccountConflict` and writes nothing to `organizations` or `installations` when the installation already records a different `github_account_id` or is already linked to an organisation with a different `(provider, github_id)`, and likewise rolls back and writes nothing when the installation has vanished (`InstallationUnavailable`) or a GitHub account ID is non-positive (`InvalidAccount`). Emits a `tracing::warn!` carrying the installation ID only. Webhook deliveries (`sync_installation`) do not fail on a non-linked outcome, and dashboard resyncs do not mark repositories linked to the conflicting organisation.
- **Resolve-time defence in depth (`resolve_key_for_github_repository`)**: When an installation has a linked `organization_id`, verifies that the linked `organizations` row has `provider = 'github'` and `github_id = expected_owner_id`, returning `RepositoryModelLookup::OwnerMismatch` (403, zero provider calls) otherwise.

Existing installations start working with hosted CI-decide after one dashboard visit by someone with access to them, or after any installation webhook.
