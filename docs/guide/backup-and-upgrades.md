---
description: Back up and restore OwlSpace consistently, rehearse recovery, and upgrade Core independently of the Gateway.
---

# Backup and upgrades

A recoverable backup contains **PostgreSQL, file payloads, and the corresponding settings and keys**. Capture them while writes are stopped. A database-only restore can show Cards and file metadata while leaving file contents unavailable.

## Back up a consistent set

For the default combined deployment, run from the deployment directory. This pauses writes, creates a PostgreSQL custom-format dump and streams the local file volume into an archive. If you use multiple Core replicas, stop all writers and their workers before copying. Keep archives off-host with encryption and controlled access.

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

If a step fails, treat the output as incomplete and bring the service back after diagnosing the error. Record the image tag or digest used for the backup. The default config tar is not encrypted; include mounted secrets or recoverable versions from your secret manager. Preserve the internal secret, webhook and Connector key, VAPID keys, OwlAuth settings, database and storage credentials. For S3 take a matching snapshot or copy of published objects, preserving keys and checksum metadata.

## Restore and verify

Restore to a clean, separately named Compose project. Changing only the directory is insufficient because the manifests declare project and volume names. Preserve the database role names and grant serving/migration privileges; `pg_dump -Fc` is a database archive, not a backup of cluster-wide roles. Restore the dump with `pg_restore --exit-on-error --single-transaction`, restore the payload volume or S3 snapshot, supply the matching secrets, and start OwlSpace with the recorded image. Follow the [complete isolated restore commands](https://github.com/owlfoundry/owlspace/blob/main/deploy/self-host/README.md#restore-to-a-blank-stack).

Check Core `/readyz`, open a known Card, and freshly download a known file and compare its SHA-256. Refresh a Connector catalog to check its recovered credentials. Readiness checks migration history and stored webhook-key compatibility when applicable; a file download is a separate check of the payload store.

To rehearse with disposable data and isolated ports, run from a repository checkout with Docker, Bash, OpenSSL and Python 3:

```bash
docker build --build-arg VCS_REF="$(git rev-parse HEAD)" -t owlspace-server:rehearsal .
scripts/docker/rehearse-self-host.sh owlspace-server:rehearsal
```

The rehearsal checks backup/restore and a split Core replacement. Append `local` or `split` to run one half. The local exercise intentionally destroys its disposable backup source before restoring.

## Upgrade the database once

Back up first and check the version's migration notes. Migrations are forward-only. Apply a compatible schema expansion before replacing serving replicas; stop all older Cores before migrations their code cannot read. In particular, the multi-folder project migration `20261223110407_multi_root_projects.sql` requires retiring old Cores first.

Run `owlspace-server --migrate-only` with a direct PostgreSQL connection in `OWLSPACE_MIGRATION_DATABASE_URL` (or its `_FILE` variant) and migration privileges. Serving replicas use the separate `OWLSPACE_DATABASE_URL`, which can use a transaction pooler, and `migration_mode = "verify"`. In split Compose the `migrate` service uses the environment and does not mount the Core TOML. Verify checks the migration history; assess old/new schema compatibility before running mixed versions.

## Replace Core without dropping Gateway sockets

Set the target image. From the split deployment directory, migrate, then replace only Core:

```bash
(
  set -euo pipefail
  docker compose -f compose.split.yaml run --rm -T migrate
  docker compose -f compose.split.yaml up -d --wait --no-deps --force-recreate core
  curl --fail http://127.0.0.1:8080/api/browser/capabilities
)
```

Keep the same Gateway running to preserve Machine and browser sockets. Replacing the only Core briefly interrupts public HTTP and Core-mediated operations. To maintain HTTP availability for compatible rollouts, use a private health-aware Core load balancer, start and verify replacement capacity, then drain old replicas. Verify the public capabilities endpoint through the Gateway as well as each Core's private readiness probe.
