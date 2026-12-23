# Self-host OwlSpace

These manifests run `ghcr.io/owlfoundry/owlspace` and PostgreSQL 17. The combined manifest runs the embedded Browser app, Core, and Gateway in one process. The split manifest keeps Browser and Machine sockets on a separate Gateway while Core serves durable operations.

## Image tags

- `ghcr.io/owlfoundry/owlspace:latest`: latest stable release (`linux/amd64`, `linux/arm64`).
- `ghcr.io/owlfoundry/owlspace:<version>`: exact release version (for example `0.1.0` or `0.1.0-rc.1`). Release candidates never advance `latest`.
- `ghcr.io/owlfoundry/owlspace:dev`: latest automated build from `main`.

## Quickstart

Install Docker, Docker Compose, and `curl`. Start the combined stack from a release or from your checkout, then [complete first-run setup](#first-run-setup).

### From a GitHub Release

With Bash and `openssl` installed, run these commands from a directory where `owlspace` does not already exist. The Compose manifest from [v0.1.0](https://github.com/owlfoundry/owlspace/releases/tag/v0.1.0) pins the server image to that release. Leave `OWLSPACE_IMAGE_TAG` unset to keep the pin.

```bash
(
  set -eu
  umask 077
  mkdir owlspace
  cd owlspace
  release=https://github.com/owlfoundry/owlspace/releases/download/v0.1.0
  curl -fsSL "$release/owlspace-compose.yaml" -o compose.yaml
  curl -fsSL "$release/owlspace.example.toml" -o owlspace.local.toml
  chmod 0644 owlspace.local.toml
  password=$(openssl rand -hex 24)
  printf '%s\n' \
    "POSTGRES_PASSWORD=$password" \
    "OWLSPACE_DATABASE_URL=postgresql://owlspace:$password@postgres:5432/owlspace" \
    "OWLSPACE_MIGRATION_DATABASE_URL=postgresql://owlspace:$password@postgres:5432/owlspace" \
    "OWLSPACE_STORAGE_LOCAL_DIR=/var/lib/owlspace/files" \
    > .env
  docker compose up -d --wait
)
```

For a split deployment from the same release, save `owlspace-compose-split.yaml` as `compose.split.yaml` and `owlspace.env.example` as `.env.example`. Keep the names of `owlspace.example.toml` and `owlspace-gateway.example.toml`, then follow [Split Gateway and Core](#split-gateway-and-core) in your release deployment directory.

### From a repository checkout

From `deploy/self-host`, prepare the configuration:

```bash
umask 077
cp .env.example .env
chmod 0600 .env
cp owlspace.example.toml owlspace.local.toml
chmod 0644 owlspace.local.toml
```

The copied password is for a loopback-only trial. For an actual deployment, set a strong `POSTGRES_PASSWORD` in `.env` **before starting the stack**. The example `.env` derives both PostgreSQL URLs from `POSTGRES_*`; `openssl rand -hex 24` generates a password that needs no escaping. Percent-encode reserved characters when supplying URLs manually. Changing `.env` alone does not rotate the password in an initialized PostgreSQL volume.

```bash
docker compose config --quiet
docker compose up -d --wait
```

### First-run setup

Keep the deployment directory private. The container reads the mounted TOML as UID `10001`. Space Files uses `/var/lib/owlspace/files` on the persistent `owlspace_data` volume; PostgreSQL uses the separate `owlspace_postgres_data` volume. Use shared S3-compatible object storage for a [split deployment](#split-gateway-and-core) or multiple Core replicas.

1. **Open OwlSpace.** Check the combined stack with `curl --fail http://127.0.0.1:8080/readyz`, then open <http://127.0.0.1:8080> in a browser.
2. **Create the owner account.** Complete **First-run setup** and sign in to the default Workspace. The `/setup` screen submits `POST /api/browser/setup` (`201 Created`).
3. **Connect a Machine and an Agent.** Follow the [CLI onboarding guide](../../crates/owlspace-cli/README.md#enroll-a-machine-and-connect-an-agent). Use the Compose host for the loopback quickstart or a reachable HTTPS origin for a different Machine. Keep **Read Workspace data** selected and grant **Write Workspace data** so the Agent can update the example Card. Before automatic dispatch, [qualify the runtime](../../crates/owlspace-cli/README.md#qualify-the-runtime-for-automatic-dispatch).
4. **Dispatch the first Card.** Create a Card on a Board and move it to **Ready**. Once its prerequisites are met, select an **Execution Agent** to dispatch it automatically. Follow the claim, progress, and comments on the Card.

For remote access, terminate TLS at a reverse proxy and set `OWLSPACE_PUBLIC_ORIGIN` to the exact external origin (scheme, host, and port; no path). Keep the default loopback binding when the proxy is on the same host, finish setup before enabling public ingress, and keep `/internal/` private. If you change `OWLSPACE_PORT` for loopback use, change the origin to match. Compose probes the fixed container ports; change the mappings and health checks together if you change those listeners.

## Configuration

The native binary and container use the same order, from lowest to highest precedence: built-in defaults, one explicitly selected TOML file (`--config` or `OWLSPACE_CONFIG`, with the CLI selector winning), environment variables, then explicit CLI options. Use `false` in the environment or `--auth-local-signup-enabled=false` in the CLI to override an enabled setting. The binary binds `127.0.0.1:8080` by default. In a container, set `bind = "0.0.0.0:8080"` in TOML for traffic from outside the container.

[The example TOML](owlspace.example.toml) shows the supported file settings. Compose selects the mounted file with `--config`; `OWLSPACE_ALL_CONFIG`, `OWLSPACE_CORE_CONFIG`, and `OWLSPACE_GATEWAY_CONFIG` select host file paths. Pass container settings through `.env` or in a Compose override. `POSTGRES_*` initializes PostgreSQL and, in the example `.env`, supplies the two interpolated connection URLs. `RUST_LOG` controls log verbosity. The split manifest pins the roles, container binds, and serving migration mode with CLI flags.

| `[server]` TOML field                | Environment variable                          | CLI option                             | Built-in default |
| ------------------------------------ | --------------------------------------------- | -------------------------------------- | ---------------- |
| `mode`                               | `OWLSPACE_MODE`                               | `--mode`                               | `all`            |
| `scheduler`                          | `OWLSPACE_SCHEDULER`                          | `--scheduler`                          | `internal`       |
| `db_max_connections`                 | `OWLSPACE_DB_MAX_CONNECTIONS`                 | `--db-max-connections`                 | `5` (1–32)       |
| `maintenance_interval`               | `OWLSPACE_MAINTENANCE_INTERVAL`               | `--maintenance-interval`               | `6h`             |
| `scheduler_max_wait`                 | `OWLSPACE_SCHEDULER_MAX_WAIT`                 | `--scheduler-max-wait`                 | `60s`            |
| `max_active_event_triggers`          | `OWLSPACE_MAX_ACTIVE_EVENT_TRIGGERS`          | `--max-active-event-triggers`          | unlimited        |
| `audit_retention_days`               | `OWLSPACE_AUDIT_RETENTION_DAYS`               | `--audit-retention-days`               | indefinite       |
| `bind`                               | `OWLSPACE_BIND`                               | `--bind`                               | `127.0.0.1:8080` |
| `migration_mode`                     | `OWLSPACE_MIGRATION_MODE`                     | `--migration-mode`                     | `verify`         |
| `auth_local_password_enabled`        | `OWLSPACE_AUTH_LOCAL_PASSWORD_ENABLED`        | `--auth-local-password-enabled`        | `true`           |
| `auth_local_session_renewal_enabled` | `OWLSPACE_AUTH_LOCAL_SESSION_RENEWAL_ENABLED` | `--auth-local-session-renewal-enabled` | `false`          |
| `auth_owlauth_enabled`               | `OWLSPACE_AUTH_OWLAUTH_ENABLED`               | `--auth-owlauth-enabled`               | `false`          |
| `auth_local_signup_enabled`          | `OWLSPACE_AUTH_LOCAL_SIGNUP_ENABLED`          | `--auth-local-signup-enabled`          | `false`          |

| Top-level TOML field    | Environment variable             | Purpose                                                               |
| ----------------------- | -------------------------------- | --------------------------------------------------------------------- |
| `public_origin`         | `OWLSPACE_PUBLIC_ORIGIN`         | Canonical app origin; binary default `http://localhost:8080`          |
| `pwa_base_path`         | `OWLSPACE_PWA_BASE_PATH`         | PWA mount and human-facing links; default `/`; also `--pwa-base-path` |
| `core_url`              | `OWLSPACE_CORE_URL`              | Gateway's trusted upstream Core or Core load balancer                 |
| `gateway_url`           | `OWLSPACE_GATEWAY_URL`           | Core's trusted Gateway callback origin                                |
| `gateway_internal_bind` | `OWLSPACE_GATEWAY_INTERNAL_BIND` | Separate Gateway control listener                                     |

Omit `audit_retention_days` to skip automatic audit deletion by default. If configured, set an integer from 1 to 36,500 days. The effective Organization authority policy can override the deployment default; the usage APIs report the effective policy. Use `off` for `maintenance_interval` to disable the in-process maintenance timer or for `scheduler_max_wait` to disable the internal scheduler's cross-replica wait cap.

At least one provider must be configured. Local signup and local session renewal require local password auth. Multi-organization wrappers require OwlAuth with local password auth disabled. The auth environment flags accept `true`/`false` or `1`/`0`.

Local password sessions expire seven days after sign-in by default. To keep users signed in across regular foreground use, upgrade all Core replicas before setting `OWLSPACE_AUTH_LOCAL_SESSION_RENEWAL_ENABLED=true` on every replica. Activity then resets the local deadline to seven days; an unattended app does not keep the session alive. Turning the option off retains any committed deadline and stops further local renewal.

Keep mixed Core versions brief during upgrades. Older replicas do not write the sign-in binding cookie. A sign-in through an old replica can leave a previous binding in the browser, requiring sign-in again through an upgraded replica.

### Secrets

Database URLs and the internal shared secret have no CLI options. Use an inline secret or a UTF-8 file containing one value:

| Top-level TOML field       | Environment variable                | File environment variable                |
| -------------------------- | ----------------------------------- | ---------------------------------------- |
| `database_url`             | `OWLSPACE_DATABASE_URL`             | `OWLSPACE_DATABASE_URL_FILE`             |
| `migration_database_url`   | `OWLSPACE_MIGRATION_DATABASE_URL`   | `OWLSPACE_MIGRATION_DATABASE_URL_FILE`   |
| `internal_shared_secret`   | `OWLSPACE_INTERNAL_SHARED_SECRET`   | `OWLSPACE_INTERNAL_SHARED_SECRET_FILE`   |

For TOML file sources, append `_file` to the field name. Relative secret paths resolve from the process working directory; prefer absolute container paths such as `/run/secrets/owlspace_database_url`. Mount private files read-only on the service that reads them, including `migrate` if using a direct URL file. Give UID `10001` read access to the TOML and mounted secrets. The loader removes one trailing LF or CRLF from a secret file. It rejects multiple sources for the same setting in one layer and only reads the winning file when the selected operation needs it.

Use an independent, random Bearer token (for example, `openssl rand -hex 32`) for the internal shared secret. Split mode shares it between Gateway and Core. With external scheduling, use Core mode and keep the job routes private. Leave optional variables unset rather than assigning empty strings.

## Payload storage

Storage is configured by environment, rather than a `[files]` TOML table. Core and All open the payload store; Gateway does not.

| Environment variable             | Purpose                                                                             |
| -------------------------------- | ----------------------------------------------------------------------------------- |
| `OWLSPACE_STORAGE_LOCAL_DIR`     | Persistent local directory, `/var/lib/owlspace/files` in the copied Compose example |
| `OWLSPACE_STORAGE_S3_ENDPOINT`   | S3-compatible HTTP(S) endpoint, with path-style addressing                          |
| `OWLSPACE_STORAGE_S3_BUCKET`     | Existing private bucket                                                             |
| `OWLSPACE_STORAGE_S3_REGION`     | Signing region; defaults to `us-east-1`                                             |
| `OWLSPACE_STORAGE_S3_ACCESS_KEY` | Bucket access key; alternatively use `OWLSPACE_STORAGE_S3_ACCESS_KEY_FILE`          |
| `OWLSPACE_STORAGE_S3_SECRET_KEY` | Bucket secret key; alternatively use `OWLSPACE_STORAGE_S3_SECRET_KEY_FILE`          |

Use local storage with one Core. Set a persistent `OWLSPACE_INTERNAL_SHARED_SECRET` if you want issued local download URLs to survive a restart until their normal expiry. OwlSpace derives the local download signing key from that secret. Otherwise the signing key is process-local and newly issued URLs still work after restart.

For S3, remove `OWLSPACE_STORAGE_LOCAL_DIR` and set the S3 variables. The split manifest passes only the S3 settings. Use a bucket shared by all Core replicas and an endpoint clients **and** Core can reach. Use a separate, cookieless HTTPS hostname for uploads and downloads. Allow the app origin in bucket CORS for `PUT` (including `x-amz-checksum-sha256` and `Content-Type`) and `GET`. The Core credential needs access to put, read, copy, and delete the bucket's object keys. Keep the bucket private; clients use short-lived presigned URLs.

Configure a one-day expiration rule for each staging prefix your build writes. This build writes `stage-<uuid>` at the bucket root. The S3 lifecycle configuration below covers both `stage-` and the `stage/` prefix without touching published objects. Merge these rules into the bucket's existing policy; never apply a one-day rule to the whole bucket.

```json
{
  "Rules": [
    {
      "ID": "owlspace-stage-dash",
      "Status": "Enabled",
      "Filter": { "Prefix": "stage-" },
      "Expiration": { "Days": 1 }
    },
    {
      "ID": "owlspace-stage-directory",
      "Status": "Enabled",
      "Filter": { "Prefix": "stage/" },
      "Expiration": { "Days": 1 }
    }
  ]
}
```

## Human authentication

Set the top-level `public_origin` TOML field or `OWLSPACE_PUBLIC_ORIGIN` to the exact external HTTPS origin, including the port if it is not the default. Do not include a path. Loopback HTTP is for local development. Set `pwa_base_path` or `OWLSPACE_PWA_BASE_PATH` if the public app is mounted under a prefix; `/` is the default. Auth API paths do not move with the PWA.

### Local administrator and onboarding

On an empty database, set `OWLSPACE_BOOTSTRAP_ADMIN_EMAIL` and `OWLSPACE_BOOTSTRAP_ADMIN_PASSWORD_FILE` on the Core or combined service, and mount the password file into that service. `OWLSPACE_BOOTSTRAP_ADMIN_PASSWORD` is an alternative; do not set both. The settings cannot replace an existing account. If neither bootstrap setting is supplied, `GET /api/browser/setup` reports availability (`204` when pending, otherwise `404`). The `{base_path}/setup` screen sends `POST /api/browser/setup` with the exact `Origin`. Do not expose an uninitialized local-password instance publicly before creating the first owner.

Browser mutations, including login, require the exact `Origin`. After login, also send the session cookie and session-bound `X-OwlSpace-CSRF` token from `GET /api/browser/auth/session`. Core rate-limits anonymous authentication requests per replica by the TCP peer IP and ignores forwarded IP headers. A reverse proxy that shares one upstream source IP also shares that rate-limit bucket. Password confirmation is good for ten minutes on that session. Directly created accounts must change their initial password before using ordinary authenticated endpoints.

Owners can issue ten-minute, single-use reset links without SMTP. A Browser client handles `{base_path}/reset-password/{token}` and submits the token and new password to `POST /api/browser/auth/reset-password`; the embedded app includes the reset screen. Do not log reset paths, cookies, or callback query strings at the reverse proxy.

### OwlAuth

Enable `OWLSPACE_AUTH_OWLAUTH_ENABLED` on Core. Leave `OWLSPACE_AUTH_LOCAL_PASSWORD_ENABLED=true` for hybrid sign-in or set it to `false` for OwlAuth-only sign-in. Configure these settings on every Core replica:

| Environment variable                       | Value                                                  |
| ------------------------------------------ | ------------------------------------------------------ |
| `OWLSPACE_OWLAUTH_ORIGIN`                  | OwlAuth Runtime and Server API origin                  |
| `OWLSPACE_OWLAUTH_PROJECT_PUBLIC_ID`       | Public Project identifier used by Runtime and JWKS     |
| `OWLSPACE_OWLAUTH_PROJECT_ID`              | Internal Project UUID used by the Server API           |
| `OWLSPACE_OWLAUTH_APP_ID`                  | Public Application identifier used by Runtime          |
| `OWLSPACE_OWLAUTH_APPLICATION_ID`          | Internal Application UUID                              |
| `OWLSPACE_OWLAUTH_PUBLISHABLE_KEY`         | Application publishable key                            |
| `OWLSPACE_OWLAUTH_SERVER_KEY`              | Server key for live introspection and recovery lookups |
| `OWLSPACE_OWLAUTH_ENCRYPTION_KEY`          | Shared 32-byte key encoded as unpadded Base64url       |
| `OWLSPACE_OWLAUTH_WEBHOOK_SECRET`          | Application webhook signing secret                     |
| `OWLSPACE_OWLAUTH_PREVIOUS_WEBHOOK_SECRET` | Optional previous signing secret during overlap        |

All five key and secret settings accept a `_FILE` source instead of the inline variable. Register the exact redirect URI `{public_origin}/api/browser/auth/owlauth/callback` and the webhook endpoint `{public_origin}/api/webhooks/owlauth` in OwlAuth. OwlSpace uses the OwlAuth Runtime handoff with S256 PKCE, then verifies the Runtime access token against the Project JWKS. It does not expose upstream tokens to the Browser.

On an OwlAuth release that supports idle renewal, opt in on the Application's session policy. Users must sign in again to receive a renewable session; existing fixed sessions and sessions issued by older OwlAuth servers keep their original deadlines. Ordinary token refresh does not extend the session. Foreground renewal respects the Application's idle window and any absolute limit, and OwlSpace caps its own deadline at seven days after successful renewal. The local password renewal switch does not affect OwlAuth.

The first OwlAuth login has no local Organization access. On the server host, run `owlspace-server admin grant-owner --sub <subject-uuid>` using the same Core settings. `--account-id` and `--email` are alternate selectors; use exactly one. An email must match exactly one account because OwlSpace does not merge accounts by email. For owner-grant recovery in OwlAuth-only mode, restore the upstream account before running `grant-owner` again.

On the trusted Core host for a migrated single-Organization deployment, use the same settings as Core and the exact account UUID:

```bash
owlspace-server admin suspend-account --account-id <UUID>
owlspace-server admin restore-account --account-id <UUID>
owlspace-server admin revoke-sessions --account-id <UUID>
```

Suspension cannot remove the last active fixed Organization owner. Restore an OwlAuth identity upstream first when needed; local restoration keeps existing memberships and does not restore revoked human credentials. Session revocation signs out Browser sessions without suspending the account or affecting Machine credentials. Commands report the number of socket kicks still pending for the scheduler. They are unavailable in Gateway mode and are not part of the client `owlspace` CLI.

In `--mode all`, the host command commits the access change and queues durable kicks. Core denies revoked access immediately; the running server closes the affected sockets on its next scheduler tick, not on a 30-second deadline. The default cross-process discovery cap is 60 seconds. If you disable that cap or use an external scheduler in split mode, make sure another tick runs.

### Scoped credentials

PAT and exchange-code issuance requires a Browser session and fresh step-up. `mcp_only` is the default PAT surface; `all` also admits the Machine API. Both are limited by explicit Workspace scopes and current local authority. Exchange codes expire after ten minutes and are sent only as JSON to `POST /api/machine/pat-exchange`. The response reveals the PAT once. Use the retained `setup_id` to identify it later in the credential list; the code itself cannot be recovered or replayed.

## Outbound notifications

Set these optional variables on Core (or the all-in-one process). The bundled Compose profiles pass them through to that service. When choosing a `_FILE` variant, mount the file read-only in the Core container and use its container path. Set either the inline variable or its `_FILE` variant, not both.

| Variable                              | Purpose                                                                   |
| ------------------------------------- | ------------------------------------------------------------------------- |
| `OWLSPACE_WEB_PUSH_VAPID_PUBLIC_KEY`  | Uncompressed 65-byte P-256 public key encoded as unpadded base64url       |
| `OWLSPACE_WEB_PUSH_VAPID_PRIVATE_KEY` | Matching 32-byte scalar encoded as unpadded base64url; accepts `_FILE`    |
| `OWLSPACE_WEB_PUSH_VAPID_SUBJECT`     | VAPID contact URI (`mailto:` or `https:`)                                 |
| `OWLSPACE_WEBHOOK_ENCRYPTION_KEY`     | Independent 32-byte encryption key in unpadded base64url; accepts `_FILE` |

Supply all three VAPID settings to enable Web Push. Core validates the key pair at startup. Persist the VAPID pair across replicas and restarts so existing device subscriptions remain usable.

Supply the webhook encryption key to enable webhook provisioning and authenticated Connectors, including Composio. Core derives a separate Connector encryption key from it; an unauthenticated Connector does not need it. `OWLSPACE_CONNECTOR_ALLOW_PRIVATE_HTTP` defaults to `true` for LAN/self-host use. Set it to `false` to require HTTPS DNS endpoints under the Connector URL policy. Generate 32 random bytes encoded as unpadded base64url and store the result with your deployment secrets. Back up and share the same key across Core replicas. It is distinct from the per-registration HMAC signing keys and the internal Gateway secret. When the database contains webhook registrations, Core startup and `/readyz` verify that the configured key decrypts a stored signing-key envelope. Replacing the key does not rewrap existing registrations; preserve the original key to retain access to their signing keys.

Apply the schema migration and upgrade all Core replicas before enabling provisioning. Use an egress policy that restricts Core's access to sensitive local networks; the application's URL policy is not a network isolation boundary. See the [outbound webhook contract](../../spec/05-event-bus-wakeup-and-loop-guard.md#outbound-webhooks) for signature verification and retries.

## PostgreSQL migration and upgrades

The combined quickstart uses `migration_mode = "apply"` for first boot. In production, back up first, apply the schema once with `--migrate-only`, then keep serving replicas on `migration_mode = "verify"`. The migration task needs a direct PostgreSQL URL and migration privileges; it does not serve HTTP. Serving Core only needs the runtime URL, which can point to a transaction pooler. Its role needs `SELECT` on `_sqlx_migrations` and the serving privileges for application tables. Startup and `/readyz` verify history without applying migrations. Webhook-key verification also reads `id`, `organization_id`, `workspace_id`, and `signing_secret_envelope` from `outbound_webhooks`.

Apply backward-compatible schema expansions before replacing serving replicas. Retire older replicas before applying schema contracts they cannot read. See the [migration policy](../../spec/08-storage-and-migrations.md).

## Split Gateway and Core

From `deploy/self-host` or your release deployment directory, prepare the split configuration:

```bash
umask 077
cp .env.example .env
chmod 0600 .env
cp owlspace.example.toml owlspace-core.local.toml
cp owlspace-gateway.example.toml owlspace-gateway.local.toml
chmod 0644 owlspace-core.local.toml owlspace-gateway.local.toml
```

In `.env`, set a strong `POSTGRES_PASSWORD` for a new database. Configure the S3 settings above for Core and set `OWLSPACE_INTERNAL_SHARED_SECRET` to a random hex secret, or mount the same `_FILE` secret on both services. Keep port `8080` on the desired public binding; Core port `8081` and Gateway control port `8082` remain on the private network. The Gateway has no database or payload-store settings. The split manifest sets Core’s callback origin to `http://gateway:8082`; override it with `OWLSPACE_GATEWAY_URL` in `.env`. The manifest’s environment setting takes precedence over `gateway_url` in TOML. Set `gateway_url` in TOML when running the native binary without that environment override.

```bash
(
  set -euo pipefail
  docker compose -f compose.split.yaml config --quiet
  docker compose -f compose.split.yaml up -d --wait postgres
  docker compose -f compose.split.yaml run --rm -T migrate
  docker compose -f compose.split.yaml up -d --wait
  curl --fail http://127.0.0.1:8080/api/browser/capabilities
)
```

The `migrate` service runs `--migrate-only` and reads the direct URL only from `OWLSPACE_MIGRATION_DATABASE_URL` or `OWLSPACE_MIGRATION_DATABASE_URL_FILE`; it does not mount the TOML. With a transaction pooler, configure `OWLSPACE_DATABASE_URL` (pooled runtime) and `OWLSPACE_MIGRATION_DATABASE_URL` (direct) independently in `.env`, or mount and use their `_FILE` equivalents. The serving Core runs `--migration-mode verify`.

On upgrade, set the target image, run `migrate`, then replace only Core. `--wait` checks the Core health probe; the capabilities request checks that the public Gateway can proxy to Core. The Gateway’s own `/readyz` does not check Core.

```bash
(
  set -euo pipefail
  docker compose -f compose.split.yaml run --rm -T migrate
  docker compose -f compose.split.yaml up -d --wait --no-deps --force-recreate core
  curl --fail http://127.0.0.1:8080/api/browser/capabilities
)
```

Keep the same Gateway process up to preserve connected Browser and Machine sockets and their local keepalives. The example's single Core leaves a brief window without application HTTP or Core-mediated socket operations. For uninterrupted HTTP, point `core_url` at a private health-aware load balancer: start and verify replacement capacity, switch new traffic over, drain in-flight requests, then retire the old Core. Keep shared PostgreSQL, S3, and compatible internal contracts throughout. When moving from All mode to split, stop the old All process before switching; clients reconnect because its Gateway owns the old sockets. See the [Gateway contract](../../spec/09-http-ws-cli-and-mcp-contracts.md#shared-gatewaycore-contract).

## Backup and restore

Keep a consistent set of **PostgreSQL metadata, payload bytes, and deployment keys**. Back up the database and payloads from the same quiesced window: pause all serving Core replicas and their workers, and stop other applications from writing the same state. Keep archives off-host in encrypted storage with access controls. Back up the current image tag or digest, TOML, `.env`, and any mounted secret files or secret-manager versions. Preserve the webhook/Connector encryption key, any local download signing source, the shared internal secret, VAPID keys, OwlAuth keys, and database/storage access credentials. Store the key material separately from the encrypted copies it unlocks.

### Create a local backup

Run from the combined deployment directory on a trusted host. The commands use PostgreSQL 17's custom archive and stream the named volume's `files` directory out of a non-root container. The default path is `/var/lib/owlspace/files`. Adjust the archive command if you changed it.

```bash
(
  set -euo pipefail
  umask 077
  backup="$HOME/owlspace-backup-$(date -u +%Y%m%dT%H%M%SZ)"
  mkdir "$backup"
  docker compose stop owlspace
  docker compose exec -T postgres sh -ec 'pg_dump -Fc -U "$POSTGRES_USER" -d "$POSTGRES_DB"' > "$backup/database.dump"
  docker compose run --rm --no-deps -T --entrypoint tar owlspace \
    -C /var/lib/owlspace -cf - files > "$backup/payload.tar"
  tar -cf "$backup/config-and-keys.tar" .env owlspace.local.toml
  docker compose up -d --wait
)
```

If a backup step fails, discard the incomplete backup and bring the original OwlSpace service back up once you have diagnosed the failure.

The config archive covers the copied default files. Include any additional mounted secret files or recoverable secret-manager references from your deployment; the tar is sensitive and not encrypted by itself. For S3, use your provider's protected snapshot or replication/backup process to preserve published objects with their keys and checksum metadata. Verify that the database and object backup refer to the same payload set.

### Restore to a blank stack

Use a new deployment directory containing the bundled `compose.yaml`, and set `backup` to the absolute path of the recovered archive directory. The bundled manifest has a fixed default project name, so a different directory alone would still use the old project's volumes. Set a new, unused project name in the restored `.env` before starting any containers. The example uses `owlspace-restored`; choose a different name if it has already been used. Keep that name in `.env` and use it for all subsequent commands in this directory without overriding it from your shell or with `-p`.

Keep the original stack stopped or isolated. The example uses the default loopback address; if both deployments will run on the same host, use a different `OWLSPACE_PORT`, change the public origin to match, and use that address in the final probe. Restore the same PostgreSQL role/database, payload path, image, and keys. If the source used separate roles or tablespaces, recreate them before restoring; `pg_dump` backs up one database, not cluster roles.

```bash
(
  set -euo pipefail
  umask 077
  project=owlspace-restored
  test ! -e .env && test ! -e owlspace.local.toml || {
    printf 'Use an empty deployment directory with only the Compose manifest.\n' >&2
    exit 1
  }
  tar -xpf "$backup/config-and-keys.tar"
  sed -E '/^[[:space:]]*(export[[:space:]]+)?COMPOSE_PROJECT_NAME([[:space:]]*=|[[:space:]]*$)/d' .env > .env.restored
  printf '\nCOMPOSE_PROJECT_NAME=%s\n' "$project" >> .env.restored
  mv .env.restored .env
  unset COMPOSE_PROJECT_NAME
  compose() { docker compose --env-file .env -f compose.yaml "$@"; }
  compose ps -a
  containers="$(compose ps -aq)"
  volumes="$(docker volume ls -q --filter "name=${project}_")"
  if [ -n "$containers" ] || [ -n "$volumes" ]; then
    printf 'Restore project already has containers or volumes: %s\n' "$project" >&2
    exit 1
  fi
  compose up -d --wait postgres
  compose exec -T postgres sh -ec 'pg_restore --exit-on-error --single-transaction -U "$POSTGRES_USER" -d "$POSTGRES_DB"' < "$backup/database.dump"
  compose run --rm --no-deps -T --entrypoint tar owlspace \
    -C /var/lib/owlspace -xf - < "$backup/payload.tar"
  compose up -d --wait
  curl --fail http://127.0.0.1:8080/readyz
)
```

If restore fails, fix the cause and retry in a new blank project. For a customized Compose manifest, verify the resolved volume names as well; custom names or external volumes can bypass project-name isolation.

Verify a known Card, freshly download a published file and compare its SHA-256 with the original, and check a Connector by refreshing its catalog using the restored credentials. When webhook registrations exist, startup and readiness check that Core can decrypt a stored signing-key envelope. Use trusted backup files; restoring a PostgreSQL archive runs database objects from the source.

## Rehearse both workflows

From the repository root, build the packaged image and run [the rehearsal script](../../scripts/docker/rehearse-self-host.sh) on a local Docker host with Bash, OpenSSL, and Python 3:

```bash
docker build --build-arg VCS_REF="$(git rev-parse HEAD)" -t owlspace-server:rehearsal .
scripts/docker/rehearse-self-host.sh owlspace-server:rehearsal
```

The script uses isolated Compose projects and loopback ports. It destroys the source of its backup before restoring in a new project. The split exercise uses a disposable S3-compatible store, an unchanged Gateway, authenticated sockets, and a verified Core replacement; it checks Browser invalidation and replay plus Machine heartbeats and a durable delivery receipt. The single-Core outage is intentional to verify Gateway-only socket liveness. Run only one half by appending `local` or `split` to the script command.
