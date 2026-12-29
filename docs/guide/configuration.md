---
description: Configure OwlSpace server TOML, environment variables, database secrets, local or OwlAuth identity, Web Push and webhooks.
---

# Server configuration

Settings resolve from **explicit CLI flags → environment → one TOML file → built-in defaults**. Select the file with `--config` or `OWLSPACE_CONFIG`; `--config` wins. Compose mounts a file selected with `OWLSPACE_ALL_CONFIG`, `OWLSPACE_CORE_CONFIG`, or `OWLSPACE_GATEWAY_CONFIG` and passes it to the server. Split Compose also sets role, bind and serving migration mode with CLI flags. Compare your actual manifest and config before changing an environment value.

## Server fields

| `[server]` key                       | Environment variable                          | CLI flag                               | Built-in default                        |
| ------------------------------------ | --------------------------------------------- | -------------------------------------- | --------------------------------------- |
| `mode`                               | `OWLSPACE_MODE`                               | `--mode`                               | `all` (also `core`, `gateway`)          |
| `bind`                               | `OWLSPACE_BIND`                               | `--bind`                               | `127.0.0.1:8080`                        |
| `scheduler`                          | `OWLSPACE_SCHEDULER`                          | `--scheduler`                          | `internal`                              |
| `db_max_connections`                 | `OWLSPACE_DB_MAX_CONNECTIONS`                 | `--db-max-connections`                 | `5`, range 1–32                         |
| `migration_mode`                     | `OWLSPACE_MIGRATION_MODE`                     | `--migration-mode`                     | `verify`                                |
| `maintenance_interval`               | `OWLSPACE_MAINTENANCE_INTERVAL`               | `--maintenance-interval`               | `6h`                                    |
| `scheduler_max_wait`                 | `OWLSPACE_SCHEDULER_MAX_WAIT`                 | `--scheduler-max-wait`                 | `60s`                                   |
| `max_active_event_triggers`          | `OWLSPACE_MAX_ACTIVE_EVENT_TRIGGERS`          | `--max-active-event-triggers`          | Unlimited                               |
| `audit_retention_days`               | `OWLSPACE_AUDIT_RETENTION_DAYS`               | `--audit-retention-days`               | Indefinite; set 1–36,500 days to expire |
| `auth_local_password_enabled`        | `OWLSPACE_AUTH_LOCAL_PASSWORD_ENABLED`        | `--auth-local-password-enabled`        | `true`                                  |
| `auth_local_signup_enabled`          | `OWLSPACE_AUTH_LOCAL_SIGNUP_ENABLED`          | `--auth-local-signup-enabled`          | `false`                                 |
| `auth_local_session_renewal_enabled` | `OWLSPACE_AUTH_LOCAL_SESSION_RENEWAL_ENABLED` | `--auth-local-session-renewal-enabled` | `false`                                 |
| `auth_owlauth_enabled`               | `OWLSPACE_AUTH_OWLAUTH_ENABLED`               | `--auth-owlauth-enabled`               | `false`                                 |

| Top-level TOML key                                       | Environment variable                                                       | Purpose                                                          |
| -------------------------------------------------------- | -------------------------------------------------------------------------- | ---------------------------------------------------------------- |
| `public_origin`                                          | `OWLSPACE_PUBLIC_ORIGIN`                                                   | External origin, no path; native default `http://localhost:8080` |
| `pwa_base_path`                                          | `OWLSPACE_PWA_BASE_PATH`                                                   | Human-facing mount; default `/`, also `--pwa-base-path`          |
| `core_url`                                               | `OWLSPACE_CORE_URL`                                                        | Gateway's private Core or load balancer upstream                 |
| `gateway_url`                                            | `OWLSPACE_GATEWAY_URL`                                                     | Core's trusted Gateway callback origin                           |
| `gateway_internal_bind`                                  | `OWLSPACE_GATEWAY_INTERNAL_BIND`                                           | Gateway control listener                                         |
| `database_url` / `database_url_file`                     | `OWLSPACE_DATABASE_URL` / `OWLSPACE_DATABASE_URL_FILE`                     | Serving database URL; can use a transaction pooler               |
| `migration_database_url` / `migration_database_url_file` | `OWLSPACE_MIGRATION_DATABASE_URL` / `OWLSPACE_MIGRATION_DATABASE_URL_FILE` | Direct database URL for migrations                               |
| `internal_shared_secret` / `internal_shared_secret_file` | `OWLSPACE_INTERNAL_SHARED_SECRET` / `OWLSPACE_INTERNAL_SHARED_SECRET_FILE` | Shared key for private coordination calls                        |

The combined Compose example sets `bind = "0.0.0.0:8080"` and `migration_mode = "apply"` for first boot. `OWLSPACE_BIND_HOST` and `OWLSPACE_PORT` change Compose's host mapping, not the server's listener. Preserve the container probe and port mapping if you change `bind`. File storage uses [environment settings](./self-hosting.md), not a TOML storage section.

## Pass secrets as files

For a supported secret, choose an inline value or its `_FILE` variant in the same layer. Use a read-only mount readable by container UID `10001`, preferably at an absolute path such as `/run/secrets/owlspace_database_url`. The secret file contains one UTF-8 value; the loader removes one trailing LF or CRLF. Relative paths resolve from the process working directory. The database URLs and internal secret have no CLI flags; the equivalent TOML file fields end in `_file`.

## Local password sign-in

Use private first-run setup, or set `OWLSPACE_BOOTSTRAP_ADMIN_EMAIL` and `OWLSPACE_BOOTSTRAP_ADMIN_PASSWORD_FILE` before starting on an empty database. `OWLSPACE_BOOTSTRAP_ADMIN_PASSWORD` is the inline alternative. Bootstrap does not replace an existing account. The owner can issue a ten-minute one-use password reset link without SMTP. Keep reset URLs out of proxy logs.

Local signup and renewal require local password auth. With renewal off, sessions expire seven days after sign-in. Turning renewal on refreshes the seven-day deadline on eligible foreground activity. Enable it across all Core replicas after upgrading them.

## OwlAuth sign-in

Set `OWLSPACE_AUTH_OWLAUTH_ENABLED=true` on Core. Keep local passwords on for hybrid sign-in, or set `OWLSPACE_AUTH_LOCAL_PASSWORD_ENABLED=false` for OwlAuth-only sign-in. At least one sign-in provider must be enabled.

| Environment variable                       | Value                                            |
| ------------------------------------------ | ------------------------------------------------ |
| `OWLSPACE_OWLAUTH_ORIGIN`                  | OwlAuth Runtime and Server API origin            |
| `OWLSPACE_OWLAUTH_PROJECT_PUBLIC_ID`       | Public Project ID for Runtime and JWKS           |
| `OWLSPACE_OWLAUTH_PROJECT_ID`              | Internal Project UUID for the Server API         |
| `OWLSPACE_OWLAUTH_APP_ID`                  | Public Application ID for Runtime                |
| `OWLSPACE_OWLAUTH_APPLICATION_ID`          | Internal Application UUID                        |
| `OWLSPACE_OWLAUTH_PUBLISHABLE_KEY`         | Application publishable key                      |
| `OWLSPACE_OWLAUTH_SERVER_KEY`              | Server key for introspection and recovery        |
| `OWLSPACE_OWLAUTH_ENCRYPTION_KEY`          | Shared 32-byte key in unpadded base64url         |
| `OWLSPACE_OWLAUTH_WEBHOOK_SECRET`          | Application webhook signing secret               |
| `OWLSPACE_OWLAUTH_PREVIOUS_WEBHOOK_SECRET` | Optional previous signing secret during rotation |

All five key and secret variables accept `_FILE`. In OwlAuth register `{public_origin}/api/browser/auth/owlauth/callback` as the redirect URI and `{public_origin}/api/webhooks/owlauth` as the webhook. In a fixed-Organization deployment, let the first owner sign in through OwlAuth, then run `owlspace-server admin grant-owner --sub SUBJECT_UUID` on the trusted Core host with its existing settings. Use exactly one selector: `--sub`, `--account-id`, or an unambiguous `--email`. OwlAuth session renewal follows the configured Application policy, not the local-password switch.

## Web Push and outbound credentials

| Environment variable                    | Value                                                                                |
| --------------------------------------- | ------------------------------------------------------------------------------------ |
| `OWLSPACE_WEB_PUSH_VAPID_PUBLIC_KEY`    | Uncompressed P-256 public key in unpadded base64url                                  |
| `OWLSPACE_WEB_PUSH_VAPID_PRIVATE_KEY`   | Matching 32-byte scalar in unpadded base64url; accepts `_FILE`                       |
| `OWLSPACE_WEB_PUSH_VAPID_SUBJECT`       | `mailto:` or `https:` contact URI                                                    |
| `OWLSPACE_WEBHOOK_ENCRYPTION_KEY`       | Independent 32-byte key in unpadded base64url; accepts `_FILE`                       |
| `OWLSPACE_CONNECTOR_ALLOW_PRIVATE_HTTP` | Default `true`; use `false` to require HTTPS DNS endpoints for Remote MCP Connectors |

Set all three VAPID variables together, with identical keys across Core replicas. Preserve the webhook encryption key across restores and replicas. It protects outbound webhook signing secrets and provides separate derived keys for authenticated Connector and cloud Agent provider credentials. Each webhook registration still has its own signing secret. Switching to a different deployment key does not re-encrypt existing credentials.

## Maintenance and retention

Keep the default internal scheduler for ordinary self-hosting. `scheduler_max_wait = "off"` disables its cross-replica discovery cap. `maintenance_interval = "off"` disables in-process maintenance; supply an appropriate external trigger before using that setting in production. `scheduler = "external"` requires Core mode, private authenticated job routes, and an external scheduler to run due work and maintenance. See [operations and scheduling](https://github.com/owlfoundry/owlspace/blob/main/spec/10-pwa-ui-operations-and-tech-stack.md#demand-driven-scheduling-and-hibernation).

Self-hosted automation run history defaults to 30 days. Leave audit retention unset to keep audit records indefinitely unless the Organization policy sets a different effective value. Set an explicit retention policy to match operational needs, and review [backup and upgrades](./backup-and-upgrades.md) before changing infrastructure.
