---
monochange_app: refactor
---

# Run the website database on leptoskit

The server opens, migrates, and queries its SQLite file through [leptoskit's database layer](https://github.com/leptoskit/leptoskit/blob/main/docs/src/guide/22-database.md) instead of SQLx. Tables and data stay as they are, and the deployment needs no new settings.

- **First start:** the server copies the migration history from `_welds_migrations` to `_leptoskit_migrations`, then applies only what is new. `_welds_migrations` stays, so the image that ran before this release still starts after a rollback.
- **Later rollbacks:** an image that finds a migration from a newer release logs a warning and starts, instead of stopping.
- **`DATABASE_URL`:** use a plain path, such as `sqlite:///data/app.db`. A URL with options after `?` now stops startup, because the server sets the connection options itself.
- **New migrations:** add a directory with `migration.sql` and `down.sql` under `app/crates/monochange_app_db/migrations`, and name it at the end of `registry.txt`. An applied migration can no longer change; startup stops when its SQL differs.
- **Logs:** database errors keep the driver's message in the logs, while responses no longer repeat it.
