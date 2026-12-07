# Self-host OwlSpace

These manifests run `ghcr.io/owlfoundry/owlspace` and PostgreSQL 17. The deployment foundation serves health, readiness, and capability discovery. Human authentication flows, Gateway forwarding, and Remote MCP ship separately.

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
   docker compose up -d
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
| `bind`                        | `OWLSPACE_BIND`                        | `--bind`                        | `127.0.0.1:8080` |
| `migration_mode`              | `OWLSPACE_MIGRATION_MODE`              | `--migration-mode`              | `verify`         |
| `auth_local_password_enabled` | `OWLSPACE_AUTH_LOCAL_PASSWORD_ENABLED` | `--auth-local-password-enabled` | `true`           |
| `auth_owlauth_enabled`        | `OWLSPACE_AUTH_OWLAUTH_ENABLED`        | `--auth-owlauth-enabled`        | `false`          |
| `auth_local_signup_enabled`   | `OWLSPACE_AUTH_LOCAL_SIGNUP_ENABLED`   | `--auth-local-signup-enabled`   | `false`          |

At least one provider must be configured. Local signup requires local password auth, and multi-organization wrappers require OwlAuth with local password auth disabled. Boolean environment values accept `true`/`false` or `1`/`0`. The unprefixed `AUTH_*_ENABLED` names are aliases for the three auth flags in the table.

### Secrets

Passwords and database URLs have no CLI options. Use an inline secret or a UTF-8 file containing one value:

| Top-level TOML field       | Environment variable                | File environment variable                |
| -------------------------- | ----------------------------------- | ---------------------------------------- |
| `database_url`             | `OWLSPACE_DATABASE_URL`             | `OWLSPACE_DATABASE_URL_FILE`             |
| `migration_database_url`   | `OWLSPACE_MIGRATION_DATABASE_URL`   | `OWLSPACE_MIGRATION_DATABASE_URL_FILE`   |
| `bootstrap_admin_password` | `OWLSPACE_BOOTSTRAP_ADMIN_PASSWORD` | `OWLSPACE_BOOTSTRAP_ADMIN_PASSWORD_FILE` |

For TOML file sources, append `_file` to the field name. Relative secret paths resolve from the process working directory; prefer absolute container paths such as `/run/secrets/owlspace_database_url`. The loader removes one trailing LF or CRLF from a secret file. It rejects multiple sources for the same setting in one layer and only reads the winning file when the selected operation needs it.

`DATABASE_URL` and `MIGRATION_DATABASE_URL` (including their `_FILE` variants) remain aliases for deployments using the original names. Set only one alias or canonical name per field. Bootstrap administrator settings require local password auth and the matching `bootstrap_admin_email` (or `OWLSPACE_BOOTSTRAP_ADMIN_EMAIL`). Leave both unset until local account bootstrap is available.

## PostgreSQL migration and upgrades

For a quick local install, the example uses `migration_mode = "apply"` with direct and runtime URLs pointing to the same bundled server. For a production deployment:

1. Back up PostgreSQL and keep the serving process on `migration_mode = "verify"`.

2. Run the new binary with `--migrate-only`, passing only the direct PostgreSQL URL as a mounted secret or an environment setting. For example, with `OWLSPACE_MIGRATION_DATABASE_URL_FILE` set:

   ```bash
   owlspace-server --migrate-only
   ```

3. Start the new Core with just the runtime URL. On managed PostgreSQL this can point to the transaction pooler; its database role needs `SELECT` on `_sqlx_migrations`. Startup and `/readyz` verify the history without writing to the database.

Apply backward-compatible schema changes before replacing serving Core replicas. Withdraw older replicas before applying contract changes that they cannot read. See the [migration policy](../../spec/08-storage-and-migrations.md).

## Split Gateway and Core

For [compose.split.yaml](compose.split.yaml), create `owlspace-core.local.toml` from the example and set `mode = "core"` and `bind = "0.0.0.0:8081"`. Create `owlspace-gateway.local.toml` with:

```toml
[server]
mode = "gateway"
bind = "0.0.0.0:8080"
```

Start the separate services with `docker compose -f compose.split.yaml up -d`. The Gateway never opens a database pool. At this stage capability discovery is served directly by Core or by `all` mode.

## Backups

For the bundled database, keep the `owlspace_postgres_data` volume and back it up before upgrades. With the default database and user:

```bash
docker compose exec -T postgres pg_dump -U owlspace owlspace > owlspace-backup.sql
```
