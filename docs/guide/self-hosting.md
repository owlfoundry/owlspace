---
description: Self-host OwlSpace with Docker Compose and PostgreSQL 17, configure TLS and S3, or run a split Gateway and Core deployment.
---

# Self-hosting with Docker Compose

Start with the combined Docker Compose stack: one OwlSpace process and PostgreSQL 17. Keep it on loopback for first-run setup; expose a TLS endpoint when you are ready to connect Machines on other hosts.

## Start a local instance

For a pinned installation, run the following in a new, private deployment directory. The downloaded Compose manifest defaults to the release's image tag.

```sh
umask 077
release=https://github.com/owlfoundry/owlspace/releases/download/v0.14.0
curl -fsSL "$release/owlspace-compose.yaml" -o compose.yaml
curl -fsSL "$release/owlspace.env.example" -o .env
curl -fsSL "$release/owlspace.example.toml" -o owlspace.local.toml
chmod 0600 .env
chmod 0644 owlspace.local.toml
```

Alternatively, from a repository checkout run these commands in `deploy/self-host`. This manifest defaults to `latest`; set `OWLSPACE_IMAGE_TAG` in `.env` to pin a version.

```sh
umask 077
cp .env.example .env
cp owlspace.example.toml owlspace.local.toml
chmod 0600 .env
chmod 0644 owlspace.local.toml
```

Set `POSTGRES_PASSWORD` in `.env` to a new strong value before starting; `openssl rand -hex 24` generates a value that can be interpolated in the database URLs. Changing the `.env` value later does not rotate an existing database's password. Keep the TOML readable by container UID `10001` and put secrets in the protected environment or mounted files.

```sh
docker compose config --quiet
docker compose up -d --wait
curl --fail http://127.0.0.1:8080/readyz
```

Open <http://127.0.0.1:8080>, select **Start setup →**, and create the first owner on your private network before opening public ingress. Sign in and follow [Getting started](./getting-started.md). Outside the deployment host, use its reachable HTTPS origin, not loopback.

## Configure access and storage

Set `OWLSPACE_PUBLIC_ORIGIN=https://space.example.com` (scheme, host, optional non-default port; no path). Preserve the browser's `Origin` and support WebSocket upgrades under `/api/browser/ws` and `/api/machine/ws`. Block `/internal` and `/internal/` from public ingress. Keep the Compose host port bound to `127.0.0.1` when the proxy runs on the same host. The PWA path setting moves human-facing pages; API paths stay at the deployment root.

### Caddy

```text
space.example.com {
    @internal path /internal /internal/*
    respond @internal 404
    reverse_proxy 127.0.0.1:8080
}
```

### Nginx

Place `map` in the `http` block and replace certificate paths with your deployment's files:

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

Configure proxy logging to omit password-reset paths, invite links, auth callback queries and cookies.

### Local or S3 payloads

Use `OWLSPACE_STORAGE_LOCAL_DIR=/var/lib/owlspace/files` with one Core and a persistent volume. For multiple replicas or split mode use shared S3: remove the local setting and set `OWLSPACE_STORAGE_S3_ENDPOINT`, `OWLSPACE_STORAGE_S3_BUCKET`, and the access key and secret (`OWLSPACE_STORAGE_S3_ACCESS_KEY`, `OWLSPACE_STORAGE_S3_SECRET_KEY` or their `_FILE` variants). Set `OWLSPACE_STORAGE_S3_REGION` if it differs from `us-east-1`.

Use a private bucket and a separate HTTPS object-storage origin reachable by Core and file clients. In the bucket CORS policy, allow the OwlSpace origin and `PUT` and `GET`; allow `Content-Type` and `x-amz-checksum-sha256` for signed uploads. Merge the following staging rules into the existing lifecycle policy. This build writes `stage-`; the second rule also covers deployments with the `stage/` prefix. Keep published objects outside both rules.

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

## Split Gateway and Core

Use the repository's `compose.split.yaml` or download `owlspace-compose-split.yaml` and name it `compose.split.yaml`. Copy the Core and Gateway templates to `owlspace-core.local.toml` and `owlspace-gateway.local.toml`. Configure shared S3 and give both roles the same secret with `OWLSPACE_INTERNAL_SHARED_SECRET` or its `_FILE` variant. Publish only the Gateway's client port `8080`; keep Core `8081` and Gateway control `8082` private.

```sh
docker compose -f compose.split.yaml config --quiet
docker compose -f compose.split.yaml up -d --wait postgres
docker compose -f compose.split.yaml run --rm -T migrate
docker compose -f compose.split.yaml up -d --wait
curl --fail http://127.0.0.1:8080/api/browser/capabilities
```

The split manifest points Core back to `http://gateway:8082` through `OWLSPACE_GATEWAY_URL`. A successful capabilities request through the public Gateway tests its Core route. The Gateway's own `/readyz` only confirms that the Gateway is ready. See [deployment settings](./configuration.md) and [Core upgrades](./backup-and-upgrades.md).

## Back up and upgrade

Back up PostgreSQL, file payloads and deployment secrets in one consistent window. Move production serving replicas to `migration_mode = "verify"` and apply schema changes in a dedicated migration task. Follow [Backup and upgrades](./backup-and-upgrades.md) before changing the image tag.
