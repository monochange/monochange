# Run monochange.dev on leptoskit Cloud

A website release deploys itself to [leptoskit Cloud](https://github.com/leptoskit/leptoskit/blob/main/docs/src/guide/41-leptoskit-cloud.md). Before the first one can, someone has to [create the project](#create-the-project), [prepare production](#prepare-production) and [move the data and the domain](#move-production) from the DigitalOcean host. Until then a website release fails its deployment job in the first step and the old host keeps serving.

Run the commands below in `app/`. `leptoskit` stands for the version this repository pins, which `scripts/leptoskit-cli.sh` installs and prints the path of.

## What runs there

[`app/leptoskit.toml`](../leptoskit.toml) names the project, the Dockerfile and two environments:

| Environment  | Size                | Data                                                           | Sign-in returns to           |
| ------------ | ------------------- | -------------------------------------------------------------- | ---------------------------- |
| `production` | `l`, always on      | Imported once, backed up before every start and hourly         | `https://monochange.dev`     |
| `staging`    | `xs`, sleeps unused | Starts empty and is disposable; idle hibernation can remove it | The address Cloud assigns it |

Cloud builds the repository's `Dockerfile` itself and stops a build after 60 minutes. It runs the image as UID 1000 on a read-only root, with 128 MiB at `/tmp`, one 1 GiB volume at `/data` and one replica, and it stops the old server before it starts the new one. It takes the files under `/app/dist/pkg` out of the image to serve them from its edge. [`verify-cloud-image.sh`](verify-cloud-image.sh) runs the image under those conditions on every pull request that changes the website, and imports a database the way production does.

One server process holds everything: the pages, the leptoskit RPC operations, GitHub callbacks and webhooks, hosted releases, feedback, the [MCP server](MCP.md) and the automation worker. SQLite allows one writer, so `max` stays 1.

## Inspect GitHub accounts and organizations

Use **App users** and **App orgs** in the Cloud environment you want to inspect. Search by GitHub login, numeric GitHub ID or Cloud directory ID. Account search also accepts a stored email address. Lists return up to 50 entries, newest first. An account without a stored address appears by ID. Open it to see its GitHub login. The directory IDs encode the existing SQLite row IDs and stay stable when a login changes.

Cloud supplies `LEPTOSKIT_PLATFORM_ISSUER` and `LEPTOSKIT_PLATFORM_AUDIENCE` for the release. The server requires a single-use platform token for the `read` operation on this deployment. Missing configuration disables access. Browser cookies, device tokens and MCP grants confer no operator access. The verifier records spent tokens as namespaced digests in the existing OAuth nonce table. There is no account import or additional sign-in configuration.

The directory shows GitHub records and memberships stored in this environment, including personal installation owners. Production sync does not populate `organization_members`. An empty list means no membership is recorded locally. The app still checks access with GitHub, and the directory never infers a role from who installed the app. Accounts can exist before their first sign-in. The 30-day active count covers current client sessions only. Browser sessions are stateless. Activity, devices, MFA and organization setup details are unavailable. Cloud cannot impersonate users, end sessions, change roles or delete records. Manage access through the existing app and GitHub controls.

## Create the project

Cloud is an [invite-only pilot](https://github.com/leptoskit/leptoskit/blob/main/docs/src/guide/cloud/billing.md#invite-only-clouds). Its free plan has room for `staging`. `production` needs a plan that allows custom domains, size `l` and servers that never sleep.

```sh
leptoskit cloud login
leptoskit cloud project create monochange
leptoskit cloud env create staging --kind staging
```

Add `--org <organization>` to each command when the project doesn't belong to your personal organization.

## Try a change on staging

Set the secrets once. The first two can be any long random strings, and must not be production's.

```sh
openssl rand -base64 48 | leptoskit cloud secret set JWT_SECRET -e staging
openssl rand -base64 48 | leptoskit cloud secret set TOKEN_ENCRYPTION_KEY -e staging
leptoskit cloud secret set GITHUB_CLIENT_ID -e staging
leptoskit cloud secret set GITHUB_CLIENT_SECRET -e staging
```

The last two read their value from standard input. To sign in there, add `https://<staging address>/auth/callback` to the GitHub App's [callback URLs](https://docs.github.com/en/apps/creating-github-apps/registering-a-github-app/about-the-user-authorization-callback-url), or use the credentials of a GitHub App made for testing. Then deploy the working tree:

```sh
leptoskit cloud deploy -e staging
leptoskit cloud status -e staging
leptoskit cloud logs -e staging --follow
```

## Prepare production

1. **Secrets.** Copy the **exact** values of `JWT_SECRET`, `TOKEN_ENCRYPTION_KEY`, `GITHUB_CLIENT_ID`, `GITHUB_CLIENT_SECRET`, `GITHUB_APP_ID`, `GITHUB_APP_PRIVATE_KEY`, `GITHUB_APP_WEBHOOK_SECRET`, `MONOCHANGE_OIDC_AUDIENCE`, `MONOCHANGE_TOKEN` and `OPENROUTER_API_KEY` from the [existing secret item](../DEPLOY.md#production-secret-layout) with `leptoskit cloud secret set <NAME>`. A different `TOKEN_ENCRYPTION_KEY` makes the stored GitHub tokens unreadable, and a different `JWT_SECRET` signs everyone out. Copy the settings in `/opt/monochange/app.env` with `leptoskit cloud var set`. Never put a secret in `leptoskit.toml`, a build argument or source control.
2. **Backups.** Create a restic repository away from both hosts and initialize it once from a trusted machine. Set `RESTIC_REPOSITORY` (for example `s3:https://storage.example.com/bucket/monochange`), `RESTIC_PASSWORD` and the storage credentials as Cloud secrets. Keep a copy of the password somewhere else. Prefer immutable storage or an append-only restic server, with separate credentials for retention. The server refuses to start in production without a repository, or when the backup before its migrations fails.
3. **The release job.** Create a token with `leptoskit cloud token create monochange-release --scope deploy --expires <days>`. Save it as the secret `LEPTOSKIT_CLOUD_TOKEN`, and the organization's slug as the variable `LEPTOSKIT_CLOUD_ORG`, on the GitHub environment `website-production`. Keep that environment behind an approval until the move is done.
4. **The domains.** Run `leptoskit cloud domain add monochange.dev`, publish the `TXT` record it prints, then run `leptoskit cloud domain verify monochange.dev`. Do the same for `www.monochange.dev` and `app.monochange.dev`, which the server redirects to `monochange.dev`. Naming a domain in `leptoskit.toml` attaches nothing. Lower the TTL of the current records.
5. **A rehearsal.** Back up the old host's database to a second restic repository, because a server with a repository also writes to it. Before the first start of `staging`, set the `RESTIC_*` secrets for that repository, `MONOCHANGE_RESTORE_ID`, `MONOCHANGE_RESTORE_SHA256` and production's `TOKEN_ENCRYPTION_KEY` there, and raise its size to `l` for the time being. Leave out the GitHub App's private key, the webhook secret and the model key, so that it can't act on anything. Note how long the import takes: Cloud allows a server five minutes to start. Check `/tmp` too, because a snapshot and restic's cache have to fit in its 128 MiB. The operator of the cluster can raise that with `LEPTOSKIT_CLOUD_WORKER_TMP_SIZE_LIMIT_MIB`. The copy is production data, so delete the environment afterwards.

The cluster has to run a Cloud worker that sets `fsGroup: 1000` and a startup probe, which leptoskit has done since [#1490](https://github.com/leptoskit/leptoskit/pull/1490) and [#1528](https://github.com/leptoskit/leptoskit/pull/1528). An older one restarts a server that takes more than about 30 seconds to import.

## Move production

The old and the new server must never both accept writes. The site is down from step 2 until step 5, so measure that in the rehearsal and announce it.

1. **Build ahead.** Merge the website release. Its job builds the image on Cloud, and the server then refuses to start with `initial import required`. That is expected: the build is cached, so the next deployment takes minutes. The job fails.
2. **Stop the old host.** Stop the app, the workers, and the backup and deployment timers, and make sure that nothing writes to the database. GitHub keeps failed webhook deliveries, which can be [redelivered](https://docs.github.com/en/webhooks/testing-and-troubleshooting-webhooks/redelivering-webhooks) for three days.
3. **Take the final snapshot** on the old host, with this repository's script, sqlite3 and restic. The last line it prints is the digest.

   ```sh
   db=/opt/monochange/data/monochange_app.sqlite3
   app/deploy/cloud-data.sh backup "$db"
   restic snapshots --host monochange --tag cloud --json
   ```

   Restore that snapshot to an unused path and compare the two. The hashes cover every account, sealed token, session, installation, project, submission, vote and release record.

   ```sh
   app/deploy/cloud-data.sh restore "$scratch/verified.db" "$snapshot" "$digest"
   sqlite3 "$db" '.sha3sum --schema'
   sqlite3 "$scratch/verified.db" '.sha3sum --schema'
   ```

4. **Import it.** Set `MONOCHANGE_RESTORE_ID` to the snapshot and `MONOCHANGE_RESTORE_SHA256` to the digest with `leptoskit cloud var set`, check out the release's tag, and run `leptoskit cloud deploy`. The server verifies the download, never overwrites a database, and reads every stored GitHub token and model key with the configured key before it answers a request. If one can't be read, it doesn't start.
5. **Switch the domain.** Check `/healthz`, `/readyz` and the version at `/health` on the address Cloud assigned, and that a new snapshot exists. Then point `monochange.dev`, `www` and `app` at the target that `leptoskit cloud domain list` prints. A bare domain can't hold a `CNAME`; Namecheap, which hosts this zone, has an [`ALIAS` record](https://www.namecheap.com/support/knowledgebase/article.aspx/10128/2237/how-to-create-an-alias-record/) for that. Leave the mail records alone. Browsers only open `.dev` over HTTPS, so the site isn't back until Cloud has the certificate.
6. **Check people's access.** Use a browser that was signed in before the move, sign in again, use the native app and the browser extension, open a private project, and connect a test assistant. `/mcp` must reject a request without a token.
7. **Finish.** Remove both `MONOCHANGE_RESTORE_*` variables, so that a lost volume stops the server instead of bringing back old data. Re-run the failed release job, which checks the public site and publishes the release notes. Redeliver the webhooks.

## Recovery and capacity

**Before the new server accepts writes,** going back is safe: stop it, point the domain at the old host and start the old app on its untouched database.

**After that,** the old database is out of date. Stop the Cloud server, take a verified snapshot, and restore it to a fresh file on the old host. [Install the fallback Compose file](digitalocean/docker-compose.yml) first and run an image that has already run against this schema. If none has, fix the release and roll forward. Never put the snapshot from before the move over live data.

The server backs up before its migrations and then hourly, and retries a failed backup every five minutes. A disaster can lose the writes since the last one. Alert from outside when the newest snapshot is more than 75 minutes old. Run repository checks, retention and a full restore on a schedule with operator credentials, and again after changing a key, the schema or the storage.

Every deployment interrupts the site while the server restarts, because the volume has one writer. Watch the volume's 1 GiB, latency and backup time. More than one replica needs another database: changing the dialect in `leptoskit.toml` converts neither the queries nor the data.
