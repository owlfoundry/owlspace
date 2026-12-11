# Self-host OwlSpace

These manifests run `ghcr.io/owlfoundry/owlspace` and PostgreSQL 17. Core serves human authentication and scoped credential APIs alongside health, readiness, and capability discovery. The Gateway owns Browser and Machine sockets and proxies HTTP to Core. Remote MCP and the PWA authentication screens are planned features.

## Image tags

- `ghcr.io/owlfoundry/owlspace:latest`: latest stable release (`linux/amd64`, `linux/arm64`).
- `ghcr.io/owlfoundry/owlspace:<version>`: exact release version (for example `0.1.0` or `0.1.0-rc.1`). Release candidates never advance `latest`.
- `ghcr.io/owlfoundry/owlspace:dev`: latest automated build from `main`.

## Quickstart

1. From `deploy/self-host`, copy the templates:

   ```bash
   cp .env.example .env
   cp owlspace.example.toml owlspace.local.toml
   ```

2. Set a strong `POSTGRES_PASSWORD` in `.env` and update both PostgreSQL URLs in `owlspace.local.toml` to match. Percent-encode reserved characters in the URL credentials. Keep the files private; grant the container's UID `10001` read access to the TOML and any mounted secret files.

3. Start the bundled PostgreSQL server and the combined OwlSpace process:

   ```bash
   docker compose up -d --wait
   ```

4. Verify the deployment:

   ```bash
   curl --fail http://127.0.0.1:8080/healthz
   curl --fail http://127.0.0.1:8080/readyz
   curl --fail http://127.0.0.1:8080/api/browser/v1/capabilities
   curl --fail http://127.0.0.1:8080/api/machine/v1/capabilities
   ```

Compose publishes port 8080 on host loopback by default. Terminate TLS in front of it. The bundled manifests probe the fixed container ports, so update port mappings and probe URLs if you change the container listener.

## Configuration

The native binary and container use the same order, from lowest to highest precedence: built-in defaults, one explicitly selected TOML file (`--config` or `OWLSPACE_CONFIG`, with the CLI selector winning), environment variables, then explicit CLI options. Use `false` in the environment or `--auth-local-signup-enabled=false` in the CLI to override an enabled setting. The binary binds `127.0.0.1:8080` by default. In a container, set `bind = "0.0.0.0:8080"` in TOML for traffic from outside the container.

[The example TOML](owlspace.example.toml) shows the available settings. Compose selects its mounted TOML with `--config`; the host paths are configured by `OWLSPACE_ALL_CONFIG`, `OWLSPACE_CORE_CONFIG`, and `OWLSPACE_GATEWAY_CONFIG`. Neither the image nor the manifests set server defaults as environment overrides. If you add explicit overrides or mount files in Compose, do so on the relevant service. `POSTGRES_*` configures the database container only. `RUST_LOG` controls log verbosity.

| `[server]` TOML field         | Environment variable                   | CLI option                      | Built-in default |
| ----------------------------- | -------------------------------------- | ------------------------------- | ---------------- |
| `mode`                        | `OWLSPACE_MODE`                        | `--mode`                        | `all`            |
| `scheduler`                   | `OWLSPACE_SCHEDULER`                   | `--scheduler`                   | `internal`       |
| `maintenance_interval`        | `OWLSPACE_MAINTENANCE_INTERVAL`        | `--maintenance-interval`        | `6h`             |
| `scheduler_max_wait`          | `OWLSPACE_SCHEDULER_MAX_WAIT`          | `--scheduler-max-wait`          | unset            |
| `max_active_event_triggers`   | `OWLSPACE_MAX_ACTIVE_EVENT_TRIGGERS`   | `--max-active-event-triggers`   | unlimited        |
| `bind`                        | `OWLSPACE_BIND`                        | `--bind`                        | `127.0.0.1:8080` |
| `migration_mode`              | `OWLSPACE_MIGRATION_MODE`              | `--migration-mode`              | `verify`         |
| `auth_local_password_enabled` | `OWLSPACE_AUTH_LOCAL_PASSWORD_ENABLED` | `--auth-local-password-enabled` | `true`           |
| `auth_owlauth_enabled`        | `OWLSPACE_AUTH_OWLAUTH_ENABLED`        | `--auth-owlauth-enabled`        | `false`          |
| `auth_local_signup_enabled`   | `OWLSPACE_AUTH_LOCAL_SIGNUP_ENABLED`   | `--auth-local-signup-enabled`   | `false`          |

At least one provider must be configured. Local signup requires local password auth, and multi-organization wrappers require OwlAuth with local password auth disabled. Boolean environment values accept `true`/`false` or `1`/`0`. The unprefixed `AUTH_*_ENABLED` names are aliases for the three auth flags in the table.

### Secrets

Database URLs and the internal shared secret have no CLI options. Use an inline secret or a UTF-8 file containing one value:

| Top-level TOML field       | Environment variable                | File environment variable                |
| -------------------------- | ----------------------------------- | ---------------------------------------- |
| `database_url`             | `OWLSPACE_DATABASE_URL`             | `OWLSPACE_DATABASE_URL_FILE`             |
| `migration_database_url`   | `OWLSPACE_MIGRATION_DATABASE_URL`   | `OWLSPACE_MIGRATION_DATABASE_URL_FILE`   |
| `internal_shared_secret`   | `OWLSPACE_INTERNAL_SHARED_SECRET`   | `OWLSPACE_INTERNAL_SHARED_SECRET_FILE`   |

For TOML file sources, append `_file` to the field name. Relative secret paths resolve from the process working directory; prefer absolute container paths such as `/run/secrets/owlspace_database_url`. The loader removes one trailing LF or CRLF from a secret file. It rejects multiple sources for the same setting in one layer and only reads the winning file when the selected operation needs it.

Core requires an internal shared secret in `external` scheduler mode. In `internal` mode, omit it to disable both private job routes. Use a random Bearer token (for example, hex or base64url) and keep `/internal/` off public ingress. Use `0`, `off`, or `disabled` to turn off the internal maintenance timer. Set a wait cap such as `30s` only when an internal scheduler needs to discover deadlines committed on another replica.

`DATABASE_URL` remains an alias for `OWLSPACE_DATABASE_URL`. Set only one source per field in each layer.

## Human authentication

Set the top-level `public_origin` TOML field or `OWLSPACE_PUBLIC_ORIGIN` to the exact external HTTPS origin, including the port if it is not the default. Do not include a path. Loopback HTTP is for local development. Set `pwa_base_path` or `OWLSPACE_PWA_BASE_PATH` if the public app is mounted under a prefix; `/` is the default. Auth API paths do not move with the PWA.

### Local administrator and onboarding

On an empty database, set `OWLSPACE_BOOTSTRAP_ADMIN_EMAIL` and `OWLSPACE_BOOTSTRAP_ADMIN_PASSWORD_FILE` on the Core or combined service, and mount the password file into that service. `OWLSPACE_BOOTSTRAP_ADMIN_PASSWORD` is an alternative; do not set both. The settings cannot replace an existing account. If neither bootstrap setting is supplied, `GET /api/browser/v1/setup` reports availability (`204` when pending, otherwise `404`). Submit first-run setup to `POST {base_path}/setup` with the exact `Origin`. Do not expose an uninitialized local-password instance publicly before creating the first owner.

Browser mutations, including login, require the exact `Origin`. After login, also send the session cookie and session-bound `X-OwlSpace-CSRF` token from `GET /api/browser/v1/auth/session`. Core rate-limits anonymous authentication requests per replica by the TCP peer IP and ignores forwarded IP headers. A reverse proxy that shares one upstream source IP also shares that rate-limit bucket. Password confirmation is good for ten minutes on that session. Directly created accounts must change their initial password before using ordinary authenticated endpoints.

Owners can issue ten-minute, single-use reset links without SMTP. A Browser client handles `{base_path}/reset-password/{token}` and submits the token and new password to `POST /api/browser/v1/auth/reset-password`; the reset screen is not bundled yet. Do not log reset paths, cookies, or callback query strings at the reverse proxy.

### OwlAuth

Enable `OWLSPACE_AUTH_OWLAUTH_ENABLED` on Core and disable `OWLSPACE_AUTH_LOCAL_PASSWORD_ENABLED` for an OwlAuth-only deployment. Configure these settings on every Core replica:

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

All five key and secret settings accept a `_FILE` source instead of the inline variable. Register the exact redirect URI `{public_origin}/api/browser/v1/auth/owlauth/callback` and the webhook endpoint `{public_origin}/api/webhooks/owlauth/v1` in OwlAuth. OwlSpace uses the OwlAuth Runtime handoff with S256 PKCE, then verifies the Runtime access token against the Project JWKS. It does not expose upstream tokens to the Browser.

The first OwlAuth login has no local Organization access. On the server host, run `owlspace-server admin grant-owner --sub <subject-uuid>` using the same Core settings. `--account-id` and `--email` are alternate selectors; use exactly one. An email must match exactly one account because OwlSpace does not merge accounts by email. For operator recovery in OwlAuth-only mode, restore the upstream account before running `grant-owner` again.

### Scoped credentials

PAT and exchange-code issuance requires a Browser session and fresh step-up. `mcp_only` is the default PAT surface; `all` also admits the Machine API. Both are limited by explicit Workspace scopes and current local authority. Exchange codes expire after ten minutes and are sent only as JSON to `POST /api/machine/v1/pat-exchange`. The response reveals the PAT once. Use the retained `setup_id` to identify it later in the credential list; the code itself cannot be recovered or replayed.

## Outbound notifications

Set these optional variables on Core (or the all-in-one process). The bundled Compose profiles pass them through to that service. When choosing a `_FILE` variant, mount the file read-only in the Core container and use its container path. Set either the inline variable or its `_FILE` variant, not both.

| Variable                              | Purpose                                                                   |
| ------------------------------------- | ------------------------------------------------------------------------- |
| `OWLSPACE_WEB_PUSH_VAPID_PUBLIC_KEY`  | Uncompressed 65-byte P-256 public key encoded as unpadded base64url       |
| `OWLSPACE_WEB_PUSH_VAPID_PRIVATE_KEY` | Matching 32-byte scalar encoded as unpadded base64url; accepts `_FILE`    |
| `OWLSPACE_WEB_PUSH_VAPID_SUBJECT`     | VAPID contact URI (`mailto:` or `https:`)                                 |
| `OWLSPACE_WEBHOOK_ENCRYPTION_KEY`     | Independent 32-byte encryption key in unpadded base64url; accepts `_FILE` |

Supply all three VAPID settings to enable Web Push. Core validates the key pair at startup. Persist the VAPID pair across replicas and restarts so existing device subscriptions remain usable.

Supply the webhook encryption key to enable webhook provisioning. Generate it with a cryptographically secure random generator, for example `openssl rand -base64 32 | tr '+/' '-_' | tr -d '=\n'`, and store it with your deployment secrets. Back up and share the same key across Core replicas. It is distinct from the per-registration HMAC signing keys and the internal Gateway secret. When the database contains webhook registrations, Core startup and `/readyz` verify that the configured key decrypts a stored signing-key envelope. Replacing the key does not rewrap existing registrations; preserve the original key to retain access to their signing keys.

Apply the schema migration and upgrade all Core replicas before enabling provisioning. Use an egress policy that restricts Core's access to sensitive local networks; the application's URL policy is not a network isolation boundary. See the [outbound webhook contract](../../spec/05-event-bus-wakeup-and-loop-guard.md#outbound-webhooks) for signature verification and retries.

## PostgreSQL migration and upgrades

For a quick local install, the example uses `migration_mode = "apply"` with direct and runtime URLs pointing to the same bundled server. For a production deployment:

1. Back up PostgreSQL and keep the serving process on `migration_mode = "verify"`.

2. Run the new binary with `--migrate-only`, passing only the direct PostgreSQL URL as a mounted secret or an environment setting. For example, with `OWLSPACE_MIGRATION_DATABASE_URL_FILE` set:

   ```bash
   owlspace-server --migrate-only
   ```

3. Start the new Core with just the runtime URL. On managed PostgreSQL this can point to the transaction pooler; its database role needs `SELECT` on `_sqlx_migrations`. Startup and `/readyz` verify the history without writing to the database. The webhook key check needs `SELECT (id, organization_id, workspace_id, signing_secret_envelope)` on `outbound_webhooks`.

Apply backward-compatible schema changes before replacing serving Core replicas. Withdraw older replicas before applying contract changes that they cannot read. See the [migration policy](../../spec/08-storage-and-migrations.md).

## Split Gateway and Core

For [compose.split.yaml](compose.split.yaml), create `owlspace-core.local.toml` from the example. Point its top-level `gateway_url` at `http://gateway:8082` and set `mode = "core"` and `bind = "0.0.0.0:8081"` in `[server]`. Keep the existing PostgreSQL and public-origin settings.

Create `owlspace-gateway.local.toml` with:

```toml
core_url = "http://core:8081"
gateway_internal_bind = "0.0.0.0:8082"

[server]
mode = "gateway"
bind = "0.0.0.0:8080"
```

Give Core and Gateway the same `internal_shared_secret` or `internal_shared_secret_file`. Use a fresh high-entropy secret and keep it out of version control. Port `8080` serves clients; `8081` and `8082` stay on the private Compose network. If you split them across hosts, use private network routing or TLS for both internal directions.

Run `docker compose -f compose.split.yaml up -d`. The Gateway has no database settings. Keep it running during Core rollouts to retain sockets. See the [Gateway contract](../../spec/09-http-ws-cli-and-mcp-contracts.md#shared-gatewaycore-contract) for socket paths and routing semantics.

`--mode all` joins the adapters in one process and runs the internal scheduler. Use `--mode core` for external scheduling. Stop the old Gateway before switching between All and split against the same database: clients will reconnect because All carriers live in the old process.

## Backups

For the bundled database, keep the `owlspace_postgres_data` volume and back it up before upgrades. With the default database and user:

```bash
docker compose exec -T postgres pg_dump -U owlspace owlspace > owlspace-backup.sql
```
