# Self-Hosting OwlSpace with Docker Compose

This directory provides turnkey Docker Compose stacks for running `ghcr.io/owlfoundry/owlspace` against PostgreSQL 17.

## Image tags

- `ghcr.io/owlfoundry/owlspace:latest`: latest stable release (`linux/amd64`, `linux/arm64`).
- `ghcr.io/owlfoundry/owlspace:<version>`: exact release version (for example `0.1.0` or `0.1.0-rc.1`). Release candidates never advance `latest`.
- `ghcr.io/owlfoundry/owlspace:dev`: latest automated build from `main`.

## Quickstart (single-node `--mode all`)

1. Copy the environment template and set a strong `POSTGRES_PASSWORD`:

```bash
cd deploy/self-host
cp .env.example .env
```

2. Start PostgreSQL 17 and OwlSpace:

```bash
docker compose up -d
```

3. Verify liveness and readiness:

```bash
curl http://127.0.0.1:8080/healthz
curl http://127.0.0.1:8080/readyz
curl http://127.0.0.1:8080/api/browser/v1/capabilities
```

By default, OwlSpace binds only to `127.0.0.1:8080`. Terminate TLS in front of it with a reverse proxy (Caddy, Nginx, or Traefik) that forwards HTTP and WebSocket upgrades.

## Split Gateway + Core topology

For rollouts that keep client WebSocket connections decoupled from Core restarts, use [compose.split.yaml](compose.split.yaml):

```bash
docker compose -f compose.split.yaml up -d
```

- `gateway` runs `--mode gateway` with no database credentials.
- `core` runs `--mode core --scheduler internal` against PostgreSQL 17 and `/var/lib/owlspace`.

## Upgrades and backups

To upgrade to a new image tag:

```bash
# Update OWLSPACE_IMAGE_TAG in .env (or keep latest), then:
docker compose pull
docker compose up -d
```

Durable state lives in the `owlspace_postgres_data` and `owlspace_data` Docker volumes. Back up PostgreSQL with `pg_dump` before major upgrades:

```bash
docker compose exec -T postgres pg_dump -U owlspace owlspace > owlspace-backup.sql
```
