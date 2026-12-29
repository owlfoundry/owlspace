---
description: 配置 OwlSpace 服务端 TOML、环境变量、数据库机密、本地或 OwlAuth 身份认证、Web Push 与 Webhook。
---

# 服务端配置

配置优先级从高到低为**显式 CLI 参数 → 环境变量 → 一个 TOML 文件 → 内置默认值**。`--config` 或 `OWLSPACE_CONFIG` 用于选择文件，前者优先。Compose 通过 `OWLSPACE_ALL_CONFIG`、`OWLSPACE_CORE_CONFIG` 或 `OWLSPACE_GATEWAY_CONFIG` 选择要挂载的文件，并将其传给服务端。分离部署的 Compose 还用 CLI 参数指定角色、监听地址和服务端迁移模式。修改环境变量前，先核对实际使用的清单和配置。

## 服务端字段

| `[server]` 字段                      | 环境变量                                      | CLI 参数                               | 内置默认值                    |
| ------------------------------------ | --------------------------------------------- | -------------------------------------- | ----------------------------- |
| `mode`                               | `OWLSPACE_MODE`                               | `--mode`                               | `all`，另有 `core`、`gateway` |
| `bind`                               | `OWLSPACE_BIND`                               | `--bind`                               | `127.0.0.1:8080`              |
| `scheduler`                          | `OWLSPACE_SCHEDULER`                          | `--scheduler`                          | `internal`                    |
| `db_max_connections`                 | `OWLSPACE_DB_MAX_CONNECTIONS`                 | `--db-max-connections`                 | `5`，范围 1–32                |
| `migration_mode`                     | `OWLSPACE_MIGRATION_MODE`                     | `--migration-mode`                     | `verify`                      |
| `maintenance_interval`               | `OWLSPACE_MAINTENANCE_INTERVAL`               | `--maintenance-interval`               | `6h`                          |
| `scheduler_max_wait`                 | `OWLSPACE_SCHEDULER_MAX_WAIT`                 | `--scheduler-max-wait`                 | `60s`                         |
| `max_active_event_triggers`          | `OWLSPACE_MAX_ACTIVE_EVENT_TRIGGERS`          | `--max-active-event-triggers`          | 无上限                        |
| `audit_retention_days`               | `OWLSPACE_AUDIT_RETENTION_DAYS`               | `--audit-retention-days`               | 无限期；可设 1–36,500 天      |
| `auth_local_password_enabled`        | `OWLSPACE_AUTH_LOCAL_PASSWORD_ENABLED`        | `--auth-local-password-enabled`        | `true`                        |
| `auth_local_signup_enabled`          | `OWLSPACE_AUTH_LOCAL_SIGNUP_ENABLED`          | `--auth-local-signup-enabled`          | `false`                       |
| `auth_local_session_renewal_enabled` | `OWLSPACE_AUTH_LOCAL_SESSION_RENEWAL_ENABLED` | `--auth-local-session-renewal-enabled` | `false`                       |
| `auth_owlauth_enabled`               | `OWLSPACE_AUTH_OWLAUTH_ENABLED`               | `--auth-owlauth-enabled`               | `false`                       |

| TOML 顶层字段                                            | 环境变量                                                                   | 用途                                                       |
| -------------------------------------------------------- | -------------------------------------------------------------------------- | ---------------------------------------------------------- |
| `public_origin`                                          | `OWLSPACE_PUBLIC_ORIGIN`                                                   | 对外访问源，不带路径；原生程序默认 `http://localhost:8080` |
| `pwa_base_path`                                          | `OWLSPACE_PWA_BASE_PATH`                                                   | 用户页面前缀；默认 `/`，也可用 `--pwa-base-path`           |
| `core_url`                                               | `OWLSPACE_CORE_URL`                                                        | Gateway 使用的私有 Core 或负载均衡地址                     |
| `gateway_url`                                            | `OWLSPACE_GATEWAY_URL`                                                     | Core 信任的 Gateway 回调地址                               |
| `gateway_internal_bind`                                  | `OWLSPACE_GATEWAY_INTERNAL_BIND`                                           | Gateway 控制面监听地址                                     |
| `database_url` / `database_url_file`                     | `OWLSPACE_DATABASE_URL` / `OWLSPACE_DATABASE_URL_FILE`                     | 服务使用的数据库 URL；可以经过事务连接池                   |
| `migration_database_url` / `migration_database_url_file` | `OWLSPACE_MIGRATION_DATABASE_URL` / `OWLSPACE_MIGRATION_DATABASE_URL_FILE` | 迁移用的数据库直连 URL                                     |
| `internal_shared_secret` / `internal_shared_secret_file` | `OWLSPACE_INTERNAL_SHARED_SECRET` / `OWLSPACE_INTERNAL_SHARED_SECRET_FILE` | 私有协调调用的共享密钥                                     |

合并部署的 Compose 示例为首次启动设置了 `bind = "0.0.0.0:8080"` 和 `migration_mode = "apply"`。`OWLSPACE_BIND_HOST` 与 `OWLSPACE_PORT` 修改的是 Compose 的宿主机端口映射，不是服务端监听地址。修改 `bind` 时，容器探针和端口映射也要一并调整。文件内容存储通过[环境变量](./self-hosting.md)配置，没有专用 TOML 段。

## 通过文件传入机密

对于支持文件形式的机密，同一配置层只能选内联值或相应的 `_FILE` 变量。用容器 UID `10001` 可读的只读挂载，建议使用 `/run/secrets/owlspace_database_url` 这样的绝对路径。文件包含一个 UTF-8 值，加载时去掉末尾一个 LF 或 CRLF。相对路径从进程工作目录解析。数据库 URL 和内部密钥不支持 CLI 参数；相应的 TOML 文件字段以 `_file` 结尾。

## 本地密码登录

在私有网络完成首次设置，或在空数据库启动前设置 `OWLSPACE_BOOTSTRAP_ADMIN_EMAIL` 和 `OWLSPACE_BOOTSTRAP_ADMIN_PASSWORD_FILE`。使用内联密码时改设 `OWLSPACE_BOOTSTRAP_ADMIN_PASSWORD`。初始化不会覆盖已有账户。所有者无需 SMTP 即可签发十分钟内有效、仅可使用一次的密码重置链接。避免在反代日志中记录重置地址。

本地注册和会话续期都需要启用本地密码登录。关闭续期时，会话从登录起七天后过期；开启后，符合条件的前台活动会刷新七天有效期。升级所有 Core 副本后再统一开启。

## OwlAuth 登录

在 Core 设置 `OWLSPACE_AUTH_OWLAUTH_ENABLED=true`。需要混合登录时保留本地密码；只允许 OwlAuth 时设置 `OWLSPACE_AUTH_LOCAL_PASSWORD_ENABLED=false`。至少保留一种登录方式。

| 环境变量                                   | 值                                      |
| ------------------------------------------ | --------------------------------------- |
| `OWLSPACE_OWLAUTH_ORIGIN`                  | OwlAuth Runtime 和 Server API 的源      |
| `OWLSPACE_OWLAUTH_PROJECT_PUBLIC_ID`       | Runtime 和 JWKS 使用的公开项目 ID       |
| `OWLSPACE_OWLAUTH_PROJECT_ID`              | Server API 使用的内部项目 UUID          |
| `OWLSPACE_OWLAUTH_APP_ID`                  | Runtime 使用的公开应用 ID               |
| `OWLSPACE_OWLAUTH_APPLICATION_ID`          | 内部应用 UUID                           |
| `OWLSPACE_OWLAUTH_PUBLISHABLE_KEY`         | 应用可发布密钥                          |
| `OWLSPACE_OWLAUTH_SERVER_KEY`              | 用于会话核验和恢复的服务端密钥          |
| `OWLSPACE_OWLAUTH_ENCRYPTION_KEY`          | 无填充 base64url 编码的 32 字节共享密钥 |
| `OWLSPACE_OWLAUTH_WEBHOOK_SECRET`          | 应用 Webhook 签名密钥                   |
| `OWLSPACE_OWLAUTH_PREVIOUS_WEBHOOK_SECRET` | 轮换期间可选的旧签名密钥                |

这五个密钥和机密变量都支持 `_FILE`。在 OwlAuth 中登记 `{public_origin}/api/browser/auth/owlauth/callback` 为跳转回调，登记 `{public_origin}/api/webhooks/owlauth` 为 Webhook。在固定单组织的部署中，先让首位所有者通过 OwlAuth 登录，再在可信 Core 主机上沿用原有设置执行 `owlspace-server admin grant-owner --sub SUBJECT_UUID`。只能使用一种账户选择参数：`--sub`、`--account-id` 或唯一匹配的 `--email`。OwlAuth 按应用策略续期，与本地密码的续期开关无关。

## Web Push 和出站凭据

| 环境变量                                | 值                                                                               |
| --------------------------------------- | -------------------------------------------------------------------------------- |
| `OWLSPACE_WEB_PUSH_VAPID_PUBLIC_KEY`    | 无填充 base64url 编码的未压缩 P-256 公钥                                         |
| `OWLSPACE_WEB_PUSH_VAPID_PRIVATE_KEY`   | 对应的无填充 base64url 32 字节标量；支持 `_FILE`                                 |
| `OWLSPACE_WEB_PUSH_VAPID_SUBJECT`       | `mailto:` 或 `https:` 联系地址                                                   |
| `OWLSPACE_WEBHOOK_ENCRYPTION_KEY`       | 无填充 base64url 编码的独立 32 字节密钥；支持 `_FILE`                            |
| `OWLSPACE_CONNECTOR_ALLOW_PRIVATE_HTTP` | 默认 `true`；设为 `false` 后 Remote MCP 连接器必须使用带 DNS 主机名的 HTTPS 地址 |

同时设置三项 VAPID 变量，所有 Core 副本使用同一密钥对。备份还原和多副本部署中，请保留同一份 Webhook 加密密钥。它用于保护出站 Webhook 的签名密钥，并分别为需要认证的连接器和云端 Agent 供应商凭据派生加密密钥。每条 Webhook 仍有自己的签名密钥。换用新的部署密钥不会重新加密现有凭据。

## 维护与保留期限

普通自托管可沿用内置调度。`scheduler_max_wait = "off"` 取消跨副本发现的等待上限。`maintenance_interval = "off"` 关闭进程内维护定时器；生产中启用这一设置前应安排外部触发。`scheduler = "external"` 需要使用 Core 模式、带认证的私有任务路由，并由外部调度器执行到期任务和维护。详见[运维与调度](https://github.com/owlfoundry/owlspace/blob/main/spec/10-pwa-ui-operations-and-tech-stack.md#demand-driven-scheduling-and-hibernation)。

自托管的自动化运行记录默认保留 30 天。不设置审计保留期限时，日志默认无限期保留，组织策略可以覆盖这个默认值。按实际运维需求设置保留策略，并在变更基础设施前阅读[备份与升级](./backup-and-upgrades.md)。
