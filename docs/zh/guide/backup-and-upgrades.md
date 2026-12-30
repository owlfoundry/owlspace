---
description: 备份 OwlSpace 数据和密钥，演练恢复流程，并在保持 Gateway 连接的同时升级 Core。
---

# 备份与升级

暂停写入后，一起备份 **PostgreSQL、文件内容以及对应的配置和密钥**。PostgreSQL 保存卡片和文件元数据，文件内容保存在本地卷或 S3 中。

## 获取一致备份

使用默认的合并部署时，请在部署目录中运行下列命令。这组命令会暂停写入，以 PostgreSQL 自定义格式导出数据库，并将本地文件卷写入归档。部署了多个 Core 副本时，必须先停止所有写入服务及其后台任务。将归档加密保存在异地主机或存储中，限制访问权限。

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

任一步骤失败，都应将这份备份视为不完整。查明原因后，重新启动服务。记录备份时使用的镜像标签或摘要。`tar` 生成的配置归档是明文文件，保存前请加密。另行备份挂载的机密文件，或记录密钥管理系统中可恢复的版本。需要保留的配置包括内部共享密钥、Webhook 与连接器的加密密钥、VAPID 密钥、OwlAuth 设置，以及数据库和存储凭据。使用 S3 时，在暂停写入期间为已发布的对象创建快照或副本，保留对象键和校验和元数据。

## 恢复并验证

恢复时，新建一个 Compose 项目。由于清单中已指定项目名和卷名，请为新项目和存储卷分别取名，确保与原环境隔离。保留原数据库角色名称，配置运行与迁移权限；`pg_dump -Fc` 只备份数据库，不包含集群级角色。用 `pg_restore --exit-on-error --single-transaction` 恢复数据库，同时恢复文件卷或 S3 快照，提供配套密钥，再用备份记录的镜像启动 OwlSpace。参见[完整的隔离恢复命令](https://github.com/owlfoundry/owlspace/blob/main/deploy/self-host/README.md#restore-to-a-blank-stack)。

检查 Core 的 `/readyz`，确认迁移历史通过校验。若已存有相关凭据，就绪检查还会验证 Webhook 加密密钥是否匹配。打开一张已知卡片，确认数据已恢复。重新下载一份已知文件，将 SHA-256 校验和与原件对比，验证文件存储。再刷新一个连接器的工具目录，确认恢复后的凭据可用。

要用临时数据和隔离端口演练，可在仓库检出目录中使用 Docker、Bash、OpenSSL 和 Python 3 执行：

```bash
docker build --build-arg VCS_REF="$(git rev-parse HEAD)" -t owlspace-server:rehearsal .
scripts/docker/rehearse-self-host.sh owlspace-server:rehearsal
```

演练包括本地备份恢复和分离部署下的 Core 替换。只想执行其中一项时，在命令末尾加上 `local` 或 `split`。本地演练会在备份后清除临时源实例，再在空白环境中验证恢复。

## 单独执行数据库升级

先备份并查看目标版本的迁移说明。迁移只能向前执行。扩展数据库结构且兼容旧版本时，可以先迁移再替换服务副本；如果旧代码无法读取新的数据库结构，须先停掉所有旧 Core。升级到 v0.16.0 时，先等本地任务执行完毕，再停掉所有旧 Core，执行 `20261230000001_agent_folders.sql`。恢复任务前，将 Gateway 和本机 CLI、守护进程一起升级到支持新投递协议的版本。已有本地 Agent 会使用各自的内置工作目录，可在 Agent 设置中按需重新选择工作文件夹。机器发现清单和本地文件会保留。

执行 `owlspace-server --migrate-only`，在 `OWLSPACE_MIGRATION_DATABASE_URL` 或其 `_FILE` 变量中配置具备迁移权限的直连地址。提供服务的副本使用独立的 `OWLSPACE_DATABASE_URL`（可经过事务连接池），并设置 `migration_mode = "verify"`。分离部署时，通过环境变量为 Compose 的 `migrate` 服务提供配置。`verify` 模式会检查迁移历史。新旧版本同时运行前，还需确认数据库结构兼容。

## 替换 Core，保留 Gateway 连接

以下步骤适用于兼容且只需替换 Core 的升级。设置目标镜像后，在分离部署目录中执行迁移，再替换 Core：

```bash
(
  set -euo pipefail
  docker compose -f compose.split.yaml run --rm -T migrate
  docker compose -f compose.split.yaml up -d --wait --no-deps --force-recreate core
  curl --fail http://127.0.0.1:8080/api/browser/capabilities
)
```

保留原 Gateway 进程即可维持机器和浏览器的连接。替换唯一的 Core 会短暂中断公开 HTTP 和由 Core 处理的操作。如果新旧版本兼容且升级期间需要保持 HTTP 服务可用，可在内网为 Core 配置带健康检查的负载均衡器。先启动新副本并确认容量足够，再逐步将流量从旧副本切走。除了查看各个 Core 的私有就绪探针，也要通过 Gateway 验证公开的 capabilities 接口。
