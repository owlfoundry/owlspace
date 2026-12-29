---
description: 用 Docker Compose 和 PostgreSQL 17 自托管 OwlSpace，配置 TLS 与 S3，或分开部署 Gateway 和 Core。
---

# 用 Docker Compose 自托管

从合并模式开始：Docker Compose 运行一个 OwlSpace 进程和 PostgreSQL 17。首次设置时只监听回环地址；需要连接其他主机上的机器时，再提供可达的 TLS 地址。

## 启动本地实例

要固定版本，在一个新建的私有部署目录中执行下列命令。下载到的 Compose 清单默认使用同一发行版的镜像标签。

```sh
umask 077
release=https://github.com/owlfoundry/owlspace/releases/download/v0.14.0
curl -fsSL "$release/owlspace-compose.yaml" -o compose.yaml
curl -fsSL "$release/owlspace.env.example" -o .env
curl -fsSL "$release/owlspace.example.toml" -o owlspace.local.toml
chmod 0600 .env
chmod 0644 owlspace.local.toml
```

也可以检出仓库，在 `deploy/self-host` 目录运行下列命令。该清单默认使用 `latest`；在 `.env` 设置 `OWLSPACE_IMAGE_TAG` 可固定版本。

```sh
umask 077
cp .env.example .env
cp owlspace.example.toml owlspace.local.toml
chmod 0600 .env
chmod 0644 owlspace.local.toml
```

启动前在 `.env` 中把 `POSTGRES_PASSWORD` 改成新的强密码；`openssl rand -hex 24` 生成的值可直接用在数据库 URL 中。事后修改 `.env` 不会轮换现有数据库密码。确保容器 UID `10001` 能读取 TOML，将机密放在受保护的环境变量或挂载文件中。

```sh
docker compose config --quiet
docker compose up -d --wait
curl --fail http://127.0.0.1:8080/readyz
```

打开 <http://127.0.0.1:8080>，选择**开始设置 →**，在开放公网入口前先在私有网络创建第一位所有者。登录后参见[快速入门](./getting-started.md)。其他主机上的机器应使用可达的 HTTPS 地址，不能使用部署主机的回环地址。

## 配置访问地址和存储

设置 `OWLSPACE_PUBLIC_ORIGIN=https://space.example.com`（协议、主机名及可选的非默认端口，不带路径）。保留浏览器的 `Origin`，允许 `/api/browser/ws` 和 `/api/machine/ws` 升级为 WebSocket。禁止公网访问 `/internal` 和 `/internal/`。反代与服务在同一主机时，让 Compose 宿主机端口保持绑定到 `127.0.0.1`。PWA 路径前缀只移动面向用户的页面，API 仍在部署地址的根路径。

### Caddy

```text
space.example.com {
    @internal path /internal /internal/*
    respond @internal 404
    reverse_proxy 127.0.0.1:8080
}
```

### Nginx

将 `map` 放在 `http` 块内，并将证书路径替换为部署使用的文件：

```nginx
map $http_upgrade $connection_upgrade {
    default upgrade;
    '' close;
}

server {
    listen 443 ssl;
    server_name space.example.com;
    ssl_certificate /etc/nginx/tls/space.example.com.crt;
    ssl_certificate_key /etc/nginx/tls/space.example.com.key;

    location = /internal { return 404; }
    location ^~ /internal/ { return 404; }
    location / {
        proxy_pass http://127.0.0.1:8080;
        proxy_http_version 1.1;
        proxy_set_header Host $http_host;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $connection_upgrade;
        proxy_read_timeout 120s;
        proxy_buffering off;
    }
}
```

配置访问日志时，排除密码重置路径、邀请链接、认证回调的查询参数以及 Cookie。

### 本地或 S3 文件内容存储

单个 Core 可使用 `OWLSPACE_STORAGE_LOCAL_DIR=/var/lib/owlspace/files` 和持久化卷。多副本或分离部署使用共享 S3：删除本地目录配置，设置 `OWLSPACE_STORAGE_S3_ENDPOINT`、`OWLSPACE_STORAGE_S3_BUCKET`、访问密钥和机密（`OWLSPACE_STORAGE_S3_ACCESS_KEY`、`OWLSPACE_STORAGE_S3_SECRET_KEY` 或相应的 `_FILE` 变量）。区域不是 `us-east-1` 时设置 `OWLSPACE_STORAGE_S3_REGION`。

使用私有桶和独立的 HTTPS 对象存储源，Core 和文件客户端都要能访问。为桶设置 CORS，允许 OwlSpace 源的 `PUT` 和 `GET`，签名上传允许 `Content-Type` 和 `x-amz-checksum-sha256`。把下列规则合并到现有生命周期配置。本版本使用 `stage-`；第二条规则也覆盖使用 `stage/` 前缀的部署。两条规则都不要匹配已发布的对象。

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

## 拆分 Gateway 与 Core

可用仓库的 `compose.split.yaml`，或者下载 `owlspace-compose-split.yaml` 并保存为 `compose.split.yaml`。将 Core、Gateway 模板分别复制为 `owlspace-core.local.toml` 和 `owlspace-gateway.local.toml`。配置共享 S3，并用 `OWLSPACE_INTERNAL_SHARED_SECRET` 或对应的 `_FILE` 变量为两边配置同一密钥。只发布 Gateway 的客户端端口 `8080`；Core `8081` 和 Gateway 控制面 `8082` 保持私有。

```sh
docker compose -f compose.split.yaml config --quiet
docker compose -f compose.split.yaml up -d --wait postgres
docker compose -f compose.split.yaml run --rm -T migrate
docker compose -f compose.split.yaml up -d --wait
curl --fail http://127.0.0.1:8080/api/browser/capabilities
```

分离部署的清单通过 `OWLSPACE_GATEWAY_URL` 将 Core 的回调地址设为 `http://gateway:8082`。通过公开 Gateway 成功读取 capabilities，才能验证 Gateway 到 Core 的路径；Gateway 自己的 `/readyz` 只检查 Gateway 本身。进一步参见[服务端配置](./configuration.md)和 [Core 升级](./backup-and-upgrades.md)。

## 备份和升级

在同一个一致的窗口备份 PostgreSQL、文件内容和部署机密。生产服务副本应使用 `migration_mode = "verify"`，由单独的迁移任务应用架构变更。修改镜像标签之前，参见[备份与升级](./backup-and-upgrades.md)。
