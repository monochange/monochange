# leptoskit Cloud and MCP

The workspace already builds the website, projects, mobile and extension clients with leptoskit. The remaining boundaries were server startup, hosting and assistant access. Keep repository operations in the CLI, the CI and webhook protocols stable, and the existing SQLx schema and GitHub account IDs during the move.

- [x] Use leptoskit Axum in `app/crates/monochange_app/src/main.rs` with peer addresses, health checks and graceful shutdown. Both browser frontends continue to share the same server.
- [x] Add an explicit leptoskit MCP inventory in `app/crates/monochange_app/src/cloud.rs`. Use the same project permissions and automatic planning service, isolate grants from mobile sign-ins and preserve the user voting threshold.
- [x] Point the website release workflow at leptoskit Cloud. Require a verified first import, encrypted pre-migration and hourly backups, and a single persistent writer.
- [ ] Check the release image and unsigned native hosts on their runners. Run `app/deploy/mcp-plugins.sh`, `leptoskit mcp doctor --release` and the connection checks in [the assistant guide](../../../app/deploy/MCP.md) with approved provider callbacks.
- [x] Build the image with Cloud's own builder, run it under Cloud's conditions on every pull request with `app/deploy/verify-cloud-image.sh`, and add a disposable staging environment.
- [ ] Rehearse the [migration and rollback](../../../app/deploy/CLOUD.md) at production scale on the hosted Cloud, whose worker needs the volume group and startup probe. Verify an existing cookie, mobile session and sealed credentials before opening writes.
