---
description: 用 Docker Compose 和 PostgreSQL 17 自托管 OwlSpace，配置 TLS 与 S3，或分开部署 Gateway 和 Core。
---

# 用 Docker Compose 自托管

从合并模式开始：Docker Compose 运行一个 OwlSpace 进程和 PostgreSQL 17。首次设置时只监听回环地址；需要接入其他机器时，再开放 TLS 入口。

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

启动前在 `.env` 中把 `POSTGRES_PASSWORD` 改成新的强密码；`openssl rand -hex 24` 生成的值可直接用在数据库 URL 中。以后轮换密码时，需同时更新 PostgreSQL 中的密码和 `.env`。确保容器 UID `10001` 能读取 TOML，将机密放在受保护的环境变量或挂载文件中。

```sh
docker compose config --quiet
docker compose up -d --wait
curl --fail http://127.0.0.1:8080/readyz
```

打开 <http://127.0.0.1:8080>，选择**开始设置 →**，在开放公网入口前先在私有网络创建第一位所有者。登录后参见[快速入门](./getting-started.md)。从其他主机连接时，使用该部署对外提供的 HTTPS 地址。

## 配置访问地址和存储

设置 `OWLSPACE_PUBLIC_ORIGIN=https://space.example.com`（协议、主机名及可选的非默认端口，不带路径）。保留浏览器的 `Origin`，允许 `/api/browser/ws` 和 `/api/machine/ws` 升级为 WebSocket。禁止公网访问 `/internal` 和 `/internal/`。反代与服务在同一主机时，让 Compose 宿主机端口保持绑定到 `127.0.0.1`。PWA 路径前缀只影响用户页面，API 路径仍从网站根目录开始。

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

单个 Core 可使用 `OWLSPACE_STORAGE_LOCAL_DIR=/var/lib/owlspace/files` 和持久化卷。多副本或分离部署使用共享 S3：删除本地目录配置，设置 `OWLSPACE_STORAGE_S3_ENDPOINT`、`OWLSPACE_STORAGE_S3_BUCKET`、访问密钥和机密（`OWLSPACE_STORAGE_S3_ACCESS_KEY`、`OWLSPACE_STORAGE_S3_SECRET_KEY` 或相应的 `_FILE` 变量）。使用 `us-east-1` 以外的区域时，请设置 `OWLSPACE_STORAGE_S3_REGION`。

使用私有存储桶，并配置 Core 与浏览器客户端均可访问的独立 HTTPS 对象存储域名。在存储桶的 CORS 策略中，允许来自 OwlSpace 应用源的 `PUT` 和 `GET` 请求，并为签名上传放行 `Content-Type` 和 `x-amz-checksum-sha256` 请求头。将下列暂存对象清理规则合并到现有的生命周期配置中。本版本使用 `stage-` 前缀，第二条规则适用于使用 `stage/` 前缀的部署。确保已发布的对象都在清理范围之外。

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

分离部署的清单通过 `OWLSPACE_GATEWAY_URL` 将 Core 的回调地址设为 `http://gateway:8082`。访问 Gateway 的 `/readyz` 可检查 Gateway 是否就绪。要验证 Gateway 能否将请求转发给 Core，请通过 Gateway 的公开入口请求 `/api/browser/capabilities`。参见[服务端配置](./configuration.md)和 [Core 升级](./backup-and-upgrades.md)。

## 备份和升级

暂停写入后，一起备份 PostgreSQL、文件内容和部署机密。生产服务副本应使用 `migration_mode = "verify"`，由单独的迁移任务更新数据库结构。修改镜像标签之前，参见[备份与升级](./backup-and-upgrades.md)。
