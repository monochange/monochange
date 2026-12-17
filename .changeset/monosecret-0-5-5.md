---
monochange_app: fix
---

# Update monosecret to 0.5.5 with patched pgp 0.22.1

The app workspace now resolves the published `monosecret`, `monosecret_derive`, and `monosecret_rpc` 0.5.5 crates from crates.io. `monosecret` 0.5.5 upgrades its OpenPGP dependency from `pgp` 0.20.0 to `pgp` 0.22.1, which includes the fix for CVE-2026-152081 (GHSA-4vxg-2w9c-g4c9) and requires `serde_json` 1.0.157, already locked in `app/Cargo.lock`. No `monochange_app_api` API changes are required: `declare_secrets!`, `Config::try_from`, `Resolved<T>`, and the generated builder keep their existing signatures and behavior.
