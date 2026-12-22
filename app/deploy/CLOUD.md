# Move monochange.dev to leptoskit Cloud

This is a single-writer migration. The old and new processes must never accept writes at the same time. The only planned interruption is the final writer drain, snapshot, verified restore and traffic switch. Measure that window with a production-sized rehearsal before scheduling it. A fresh build, DNS propagation or a large restore can extend it. Do not promise zero downtime.

## What moves

The website and projects bundles share the leptoskit Axum process with GitHub callbacks, webhooks, hosted release APIs, feedback, MCP and the automation worker. Both browser bundles still use Leptos SSR and hydration. The server uses leptoskit's database layer on the existing SQLite tables and carries over their migration history. No identity conversion or password reset is needed. The Android and iOS guests, browser extension and repository CLI continue using the same canonical origin and their existing protocols.

## Before accepting a release

1. Create a production Cloud project named `monochange` and a separate rehearsal environment with its own volume and storage credentials. The repository root is the build context. The app's `leptoskit.toml` selects the root Dockerfile. Check that the builder supports BuildKit cache mounts and can compile both bundles. Rehearse using the release source, including a cold start and a restart.
2. Set the protected GitHub environment `website-production` variable `LEPTOSKIT_CLOUD_ORG` and secret `LEPTOSKIT_CLOUD_TOKEN` for that project. The existing release job verifies the tag and image before submitting the source to Cloud. The Cloud builder rebuilds the image. Keep the first production deployment behind environment approval until the import is ready.
3. Preserve the **exact** values of `JWT_SECRET`, `TOKEN_ENCRYPTION_KEY`, `GITHUB_CLIENT_ID` and `GITHUB_CLIENT_SECRET` as Cloud secrets. Copy the installation ID configuration, GitHub App private key and webhook secret, release token, OIDC audience, model keys and any overrides from the existing secret item and operator environment. See [the secret names](../monosecret.toml). Use the Cloud secret store, never build arguments or source control. An incorrect encryption key can make a healthy database unreadable.
4. Keep `https://monochange.dev/auth/callback`, the GitHub App registration, cookie host and HTTPS origin unchanged. Preserve the native and extension redirect allowlists. Register approved [assistant callbacks](MCP.md) separately. Prepare certificates and redirects for the apex, www and app hosts and a reversible traffic switch. Lower DNS TTL in advance if needed. Keep a maintenance response or a proxy to the **new** origin on the old host during DNS convergence.
5. The deployment requests size `l` (1 GiB RAM, matching the source host) and Cloud allocates a separate 1 GiB SQLite volume. Check that the persistent volume is mounted at `/data`, writable by UID 1000, and contains enough space for the database, WAL and growth. The default `/tmp` limit is 128 MiB. Measure peak scratch usage for a complete SQLite snapshot plus restic cache and working space. Arrange a larger `LEPTOSKIT_CLOUD_WORKER_TMP_SIZE_LIMIT_MIB` with the operator before deploying if necessary. Cloud injects `DATABASE_URL=sqlite:///data/app.db`. The image refuses to start the cloud profile against a different path. Set a single replica, no sleep, and ensure the rollout drains the previous writer before mounting the volume. Test volume survival across replacements.
6. Initialize a dedicated off-host restic repository once from a trusted operator machine. Supply `RESTIC_REPOSITORY` (for example `s3:https://storage.example.com/bucket/monochange`), `RESTIC_PASSWORD` and backend credentials to both the backup operator and the Cloud runtime. Escrow the password independently. Use immutable storage or an append-only restic service with separate retention credentials. Confirm the app can read and create snapshots. The image intentionally fails startup if its pre-migration backup fails.
7. Run `app/deploy/test-cloud-data.sh` from the repository's devenv shell. Then rehearse the same operations against an isolated copy with outbound mail, callbacks, webhook delivery and workers disabled. Record restore time, byte size, table counts, migration result and rollback time. Set `MONOCHANGE_APP_AUTOMATION=off` during the rehearsal and the production import. Check that users can still authenticate, stored tokens decrypt and a previously issued mobile credential still reads the same projects. Treat test copies as production data.

## Required Cloud runtime checks

Before cutover, confirm the installed Cloud worker produces a `Recreate` deployment for the persistent volume, sets `fsGroup: 1000` on the pod and includes a startup probe for the live endpoint. These last two settings require the accompanying leptoskit runtime change. Test the storage driver with a new claim and a replacement pod. Disk writes must work with no root privileges and a read-only root filesystem. Test that restore, backup, migrations and credential verification finish comfortably inside the five-minute startup window. Earlier workers can restart the container after about 30 seconds. The single-volume strategy also means ordinary upgrades have an interruption while the process restarts.

## Cutover

1. Pre-build and warm the target environment with disposable data. Never use the rehearsal volume for production. Seed the encrypted repository with an online backup of the old database ahead of the maintenance window to reduce the final upload. The SQLite backup API includes committed WAL transactions.
2. Drain requests at the old origin. Stop the app, background workers, cron writers, webhooks and external workers. Buffer or record pending deliveries for deduplicated replay. Ensure no writer remains. Keep the source volume intact and take a final snapshot from the old host with the release script, sqlite3 and restic available.

   ```sh
   db=/opt/monochange/data/monochange_app.sqlite3
   app/deploy/cloud-data.sh backup "$db"
   restic snapshots --host monochange --tag cloud --json
   ```

3. Record the **specific** final snapshot ID and the SHA-256 digest printed on the last line of the backup. Verify the ID and digest with a restore to an unused path. Compare the full logical database digest, schema and counts before migrating. The digest covers account IDs, encrypted OAuth credentials, session epochs, client sessions, installations, projects, submissions, votes, decisions, release records and queued work. Investigate any difference before proceeding.

   ```sh
   app/deploy/cloud-data.sh restore "$scratch/verified.db" "$snapshot" "$digest"
   sqlite3 "$db" '.sha3sum --schema'
   sqlite3 "$scratch/verified.db" '.sha3sum --schema'
   ```

4. On the empty production volume only, set `MONOCHANGE_RESTORE_ID` and `MONOCHANGE_RESTORE_SHA256` to the verified values. Start the approved rollout. The entrypoint verifies the download, integrity and foreign keys before atomically linking a new database. It refuses to overwrite an existing file. While the restore ID is set, the server checks every stored GitHub access and refresh token and model key with the configured vault before starting the worker or listening for requests. A decryption failure stops startup. Remove both restore variables after successful verification to prevent accidental replay after volume loss. Subsequent restarts use the existing database.
5. Keep public writes paused. Check `/healthz`, `/readyz`, the release version at `/health`, both web bundles, the OAuth discovery endpoints and unauthenticated `/mcp` rejection. Check migrated counts, GitHub login, a pre-cutover browser cookie, device login, project visibility and a test assistant grant. Verify a new encrypted backup exists. Only then direct traffic to Cloud, restore the original automation configuration, resume writers and replay deferred deliveries once. Monitor auth failures, database errors, queue age and duplicate deliveries.

## Recovery and capacity

Before the target accepts writes, stop it and route back to the untouched old application and volume if any gate fails. Install the [fallback Compose configuration](digitalocean/docker-compose.yml) before running the new image there. It reads the root-only secret and drops privileges. After **any** new writes, freeze Cloud first and take another verified snapshot. Rehearse the previous reader against that schema and copy the latest data to a fresh fallback volume. If incompatible, roll the application forward or reconcile data before reopening traffic. Never replace live data with the pre-cutover snapshot.

The container runs an encrypted backup before migrations and hourly thereafter. Failed periodic attempts log an error and retry every five minutes. Alert outside the application when the latest successful snapshot is older than 75 minutes, a backup fails, the loop exits, or disk space runs low. Hourly backups can lose writes since the last successful snapshot during a disaster. They do not replace the final write freeze. Schedule repository checks, independent restore drills and retention with operator credentials. Test a full restore after changing keys, database schema or storage providers.

The SQLite deployment has one writer and one replica. Increase compute within those limits. Migrate before reaching the fixed volume capacity. Monitor request latency, lock time, backup duration, WAL size and queue depth. Horizontal scaling requires a shared database migration, distributed rate limits, worker coordination and a multi-replica test before raising the replica cap. Changing the dialect in configuration alone cannot migrate the SQLite queries or data.
