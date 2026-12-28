---
monochange_app: feat
---

# Inspect GitHub accounts and organizations in LeptosKit Cloud

Open **App users** or **App orgs** for a deployed environment to search by GitHub login or ID and inspect the memberships recorded in SQLite. Production sync does not populate membership lists, so check GitHub for current access.

The server now accepts single-use Cloud `read` tokens on `/auth/operator` routes. Cloud supplies `LEPTOSKIT_PLATFORM_ISSUER` and `LEPTOSKIT_PLATFORM_AUDIENCE`. Without both settings the directory stays inaccessible. No account migration, new credentials or sign-in changes are required. Operator writes, including impersonation and session revocation, are refused.
