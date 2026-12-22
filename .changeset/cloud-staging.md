---
monochange_app: feat
---

# Try the website on leptoskit Cloud before a release

`leptoskit cloud deploy -e staging` deploys the working tree to a new `staging` environment. It starts with an empty database, signs people in at its own address and keeps no backups. Production still refuses to start without its data and an off-volume backup repository.

The [Cloud runbook](https://github.com/monochange/monochange/blob/main/app/deploy/CLOUD.md) now lists the exact commands for creating the project, preparing production and moving the data and the domain. Two things in the image changed for Cloud:

- The site is at `/app/dist` instead of `/app/site`, where Cloud looks for the files it serves from its edge. Update anything that copies files out of the image, or that sets `LEPTOSKIT_SITE_ROOT` to the old path.
- The server answers `www.` and `app.` in front of its own host with a permanent redirect, because Cloud has no proxy that does.

Building the image no longer compiles the leptoskit CLI. It downloads the binary of the pinned release and checks its digest, so a leptoskit bump also has to replace the two digests in the `Dockerfile`.
