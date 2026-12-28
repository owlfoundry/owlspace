---
description: Run OwlSpace and PostgreSQL 17 with Docker Compose, configure HTTPS and payload storage, split Gateway and Core, and plan backups and upgrades.
---

# Self-hosting with Docker Compose

Start with one OwlSpace container and PostgreSQL 17. It serves the browser app, Gateway and Core together. Use the split stack when you need to replace Core independently of the Gateway’s live connections.

## Start a local instance

Install Docker, Docker Compose and `curl`. In a fresh [repository checkout](https://github.com/owlfoundry/owlspace/tree/main/deploy/self-host), run:

```sh
cd deploy/self-host
umask 077
cp .env.example .env
chmod 0600 .env
cp owlspace.example.toml owlspace.local.toml
chmod 0644 owlspace.local.toml
```

Keep this directory private. Before the first start, replace `POSTGRES_PASSWORD` in `.env` with a strong password, for example the output of `openssl rand -hex 24`. The example derives its database URLs from these settings. Editing `.env` later will not rotate an initialized database password.

```sh
docker compose config --quiet
docker compose up -d --wait
curl --fail http://127.0.0.1:8080/readyz
```

Open <http://127.0.0.1:8080>, complete **First-run setup** and [create your first Card](./getting-started.md). For a version-pinned installation, use the [release manifests and templates](https://github.com/owlfoundry/owlspace/blob/main/deploy/self-host/README.md#from-a-github-release).

## Configure access and storage

Explicit command-line options override environment variables, which override TOML and built-in defaults. The container runs as UID `10001` and needs read access to the mounted TOML.

- **Reverse proxy:** Complete setup before exposing the service. Terminate TLS, support WebSocket upgrades and set `OWLSPACE_PUBLIC_ORIGIN` to the exact external origin, including a non-default port and no path. Keep `/internal/` private. A Machine on another host needs a reachable HTTPS origin.
- **Local files:** One Core can use `OWLSPACE_STORAGE_LOCAL_DIR` on a persistent volume. Compose uses `/var/lib/owlspace/files` by default. PostgreSQL stores metadata separately.
- **S3:** For split mode or multiple Core replicas, remove `OWLSPACE_STORAGE_LOCAL_DIR`. Configure a private shared bucket, endpoint, region and credentials. Both Core and clients need to reach the endpoint. Follow the [payload storage guide](https://github.com/owlfoundry/owlspace/blob/main/deploy/self-host/README.md#payload-storage) for CORS and staging cleanup.

## Split Gateway and Core

Use a separate deployment directory. Follow the [split configuration steps](https://github.com/owlfoundry/owlspace/blob/main/deploy/self-host/README.md#split-gateway-and-core) to create the two local TOML files and configure PostgreSQL, S3 and the same `OWLSPACE_INTERNAL_SHARED_SECRET` on both services. Only the Gateway’s public listener on `8080` needs ingress. Keep Core `8081` and Gateway control `8082` private.

Run each step after the previous one succeeds:

```sh
docker compose -f compose.split.yaml config --quiet
docker compose -f compose.split.yaml up -d --wait postgres
docker compose -f compose.split.yaml run --rm -T migrate
docker compose -f compose.split.yaml up -d --wait
curl --fail http://127.0.0.1:8080/api/browser/capabilities
```

The last request goes through the Gateway to Core. The Gateway’s `/readyz` checks the Gateway alone.

## Back up and upgrade

Pause writes across all Core replicas and workers. Capture PostgreSQL and file payloads from the same window, preserve the image version, configuration and keys, and keep encrypted backups off-host. [Rehearse a restore](https://github.com/owlfoundry/owlspace/blob/main/deploy/self-host/README.md#backup-and-restore) on a blank stack.

For a production upgrade, back up first. Apply migrations once with `--migrate-only` using a direct PostgreSQL connection, then run serving replicas with `migration_mode = "verify"`. Retire older replicas before applying a schema change they cannot read.
