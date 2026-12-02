---
monochange_app: patch
---

# Backfill `installations.github_account_id` for existing GitHub App installations

Existing GitHub App installations recorded before migration `010_add_installation_github_account_id` left `installations.github_account_id` as `NULL`, causing `POST /api/hosted_ci_decide` to reject their GitHub Actions OIDC requests with `403 repository_not_installed` until an installation webhook happened to arrive.

Two paths now populate missing account IDs without adding new GitHub API calls or changing the CI-decide request path:

- **Migration `011_backfill_installation_github_account_id`**: Runs automatically at startup and backfills `NULL` `installations.github_account_id` values for GitHub installations already linked to an organisation (`organization_id IS NOT NULL`) using `organizations.github_id`. Existing non-`NULL` values and unlinked installations are left untouched, and the migration is idempotent.
- **Dashboard legacy resync (`link_installation_organization`)**: When a dashboard visit links a previously unlinked installation to its organisation, the same `UPDATE` now sets `github_account_id = COALESCE(github_account_id, account.external_id)`. Existing values are never overwritten; if a stored value differs from the linked account ID, the stored value is kept and a warning is logged with the installation ID only.

Legacy installations with no organisation link (`organization_id IS NULL`) still require one GitHub installation webhook delivery or one dashboard visit before hosted CI-decide accepts their workflows.
