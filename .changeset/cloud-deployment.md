---
monochange_app: feat
---

# Deploy the shared server to leptoskit Cloud

The website release job now deploys to leptoskit Cloud. Before the first rollout, follow the [cutover guide](https://github.com/monochange/monochange/blob/main/app/deploy/CLOUD.md) to provision the deployment token, transfer the existing signing and encryption keys, and restore a verified SQLite snapshot. The image runs as UID 1000 and requires an encrypted off-volume backup before starting. Install the updated Compose service definition before using the DigitalOcean fallback.
