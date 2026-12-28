---
description: 用 Docker Compose 和 PostgreSQL 17 部署 OwlSpace，配置 HTTPS 和文件存储，拆分 Gateway 与 Core，并安排备份和升级。
---

# 用 Docker Compose 自托管

建议先用一个 OwlSpace 容器和 PostgreSQL 17。这个容器同时提供浏览器应用、Gateway 和 Core。如果希望更新 Core 时保持 Gateway 上的现有连接，可以选择拆分部署。

## 启动本地实例

安装 Docker、Docker Compose 和 `curl`。从新检出的[仓库](https://github.com/owlfoundry/owlspace/tree/main/deploy/self-host)根目录执行：

```sh
cd deploy/self-host
umask 077
cp .env.example .env
chmod 0600 .env
cp owlspace.example.toml owlspace.local.toml
chmod 0644 owlspace.local.toml
```

限制其他用户访问部署目录。首次启动前，把 `.env` 中的 `POSTGRES_PASSWORD` 换成强密码，例如 `openssl rand -hex 24` 的输出。示例配置会根据这些变量生成数据库连接地址。数据库初始化后，单独修改 `.env` 不会更新数据库中的密码。

```sh
docker compose config --quiet
docker compose up -d --wait
curl --fail http://127.0.0.1:8080/readyz
```

打开 <http://127.0.0.1:8080>，完成首次设置，然后[创建第一张卡片](./getting-started.md)。如需固定版本，请使用[对应发行版的部署清单和模板](https://github.com/owlfoundry/owlspace/blob/main/deploy/self-host/README.md#from-a-github-release)。

## 配置访问地址和存储

配置优先级从高到低为：显式命令行参数、环境变量、TOML 文件、内置默认值。容器以 UID `10001` 运行，需要能够读取挂载的 TOML 文件。

- **反向代理**：先完成初始化，再开放外部访问。由代理终止 TLS 并支持 WebSocket 升级。将 `OWLSPACE_PUBLIC_ORIGIN` 设为实际对外地址，包含协议和非默认端口，不含路径。限制 `/internal/` 只能从内部访问。其他机器连接时需要可达的 HTTPS 地址。
- **本地文件系统**：只有一个 Core 时，可以把 `OWLSPACE_STORAGE_LOCAL_DIR` 指向持久卷。Compose 默认使用 `/var/lib/owlspace/files`。文件元数据单独保存在 PostgreSQL 中。
- **S3**：拆分部署或运行多个 Core 副本时，移除 `OWLSPACE_STORAGE_LOCAL_DIR`，配置共享私有存储桶、服务地址、区域和凭据。Core 和客户端都要能访问该地址。跨域访问和临时对象清理规则见[文件存储指南](https://github.com/owlfoundry/owlspace/blob/main/deploy/self-host/README.md#payload-storage)。

## 拆分 Gateway 与 Core

使用独立的部署目录。按[拆分部署步骤](https://github.com/owlfoundry/owlspace/blob/main/deploy/self-host/README.md#split-gateway-and-core)创建两份本地 TOML 文件，配置 PostgreSQL、S3，并为两个服务设置相同的 `OWLSPACE_INTERNAL_SHARED_SECRET`。只需为 Gateway 的 `8080` 端口提供外部入口。Core 的 `8081` 和 Gateway 的控制端口 `8082` 只在内部网络开放。

每一步成功后再执行下一步：

```sh
docker compose -f compose.split.yaml config --quiet
docker compose -f compose.split.yaml up -d --wait postgres
docker compose -f compose.split.yaml run --rm -T migrate
docker compose -f compose.split.yaml up -d --wait
curl --fail http://127.0.0.1:8080/api/browser/capabilities
```

最后一个请求会经过 Gateway 到达 Core。Gateway 的 `/readyz` 只检查 Gateway 本身。

## 备份和升级

暂停所有 Core 副本和后台任务的写入，在同一时间窗口备份 PostgreSQL 和文件内容。同时保留镜像版本、配置和密钥，将加密备份存放在其他主机上，并在空环境中[演练恢复](https://github.com/owlfoundry/owlspace/blob/main/deploy/self-host/README.md#backup-and-restore)。

生产环境升级前先备份。使用直连 PostgreSQL 的连接，通过 `--migrate-only` 执行一次迁移，再以 `migration_mode = "verify"` 运行提供服务的副本。如果某项改动会导致旧版本无法读取新表结构，应先下线旧副本。
