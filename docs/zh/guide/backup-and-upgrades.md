---
description: 一致地备份和恢复 OwlSpace，演练恢复流程，并在不重启 Gateway 的情况下升级 Core。
---

# 备份与升级

可恢复的备份包含 **PostgreSQL、文件内容，以及对应的配置和密钥**。在停止写入的同一窗口采集这些内容。只恢复数据库时，卡片和文件元数据可能存在，但文件内容无法读取。

## 获取一致备份

默认合并部署可在部署目录中运行下列命令。它会暂停写入，以 PostgreSQL 自定义格式导出数据库，并将本地文件卷写入归档。多个 Core 副本部署必须先停止所有写入服务及其后台任务。将归档加密保存在异地主机或存储中，限制访问权限。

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

如果某一步失败，将当前输出视为不完整，并在查明原因后恢复原有服务。记录备份使用的镜像标签或摘要。默认设置的 tar 归档本身不加密；请把其他挂载机密或机密管理器中可恢复的版本也纳入备份。保留内部密钥、Webhook 与连接器加密密钥、VAPID 密钥、OwlAuth 设置、数据库和存储凭据。使用 S3 时，保存同一窗口内已发布对象的快照或副本，保留对象键和校验和元数据。

## 恢复并验证

恢复到全新、名称不同的 Compose 项目。清单会指定项目名称和存储卷，单改目录无法保证隔离。保留原数据库角色名称，配置运行与迁移权限；`pg_dump -Fc` 只备份数据库，不包含集群级角色。用 `pg_restore --exit-on-error --single-transaction` 恢复数据库，同时恢复文件卷或 S3 快照，提供配套密钥，再用备份记录的镜像启动 OwlSpace。参见[完整的隔离恢复命令](https://github.com/owlfoundry/owlspace/blob/main/deploy/self-host/README.md#restore-to-a-blank-stack)。

检查 Core 的 `/readyz`，打开一张已知卡片，重新下载一份已知文件并核对 SHA-256。刷新一个连接器目录，检查恢复后的凭据能否使用。就绪探针会检查迁移历史，必要时还会核对 Webhook 密钥；文件存储须另行通过下载验证。

要用临时数据和隔离端口演练，可在仓库检出目录中使用 Docker、Bash、OpenSSL 和 Python 3 执行：

```bash
docker build --build-arg VCS_REF="$(git rev-parse HEAD)" -t owlspace-server:rehearsal .
scripts/docker/rehearse-self-host.sh owlspace-server:rehearsal
```

演练同时检查备份恢复和分离部署的 Core 替换。追加 `local` 或 `split` 可只跑一部分。本地演练会先销毁临时备份的来源，再执行恢复。

## 单独执行数据库升级

先备份并查看目标版本的迁移说明。迁移只能向前执行。做兼容的架构扩展时，可以先迁移再替换服务副本；如果旧代码无法读取新架构，须先停掉所有旧 Core。例如，多目录项目迁移 `20261223110407_multi_root_projects.sql` 要求先停旧 Core。

执行 `owlspace-server --migrate-only`，在 `OWLSPACE_MIGRATION_DATABASE_URL` 或其 `_FILE` 变量中配置具备迁移权限的直连地址。提供服务的副本使用独立的 `OWLSPACE_DATABASE_URL`（可经过事务连接池），并设置 `migration_mode = "verify"`。分离部署中，Compose 的 `migrate` 服务只读环境变量，不挂载 Core 的 TOML。`verify` 检查迁移历史；混跑新旧版本前，仍需检查架构兼容性。

## 替换 Core，保留 Gateway 连接

设置目标镜像。在分离部署目录中执行迁移，然后只替换 Core：

```bash
(
  set -euo pipefail
  docker compose -f compose.split.yaml run --rm -T migrate
  docker compose -f compose.split.yaml up -d --wait --no-deps --force-recreate core
  curl --fail http://127.0.0.1:8080/api/browser/capabilities
)
```

保留原 Gateway 进程即可维持机器和浏览器的连接。替换唯一的 Core 会短暂中断公开 HTTP 和由 Core 处理的操作。兼容升级如需保持 HTTP 可用，使用私有的、带健康检查的 Core 负载均衡器，先启动并验证新副本容量，再排空旧副本流量。除了查看各个 Core 的私有就绪探针，也要通过 Gateway 验证公开的 capabilities 接口。
