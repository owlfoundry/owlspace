---
description: Back up and restore OwlSpace consistently, rehearse recovery, and upgrade Core independently of the Gateway.
---

# Backup and upgrades

Back up **PostgreSQL, file payloads, and the corresponding settings and keys** together while writes are paused. PostgreSQL holds Cards and file metadata. The payload store holds the file contents.

## Back up a consistent set

For the default combined deployment, run from the deployment directory. This pauses writes, creates a PostgreSQL custom-format dump, and streams the local file volume into an archive. If you use multiple Core replicas, stop all writers and their workers before copying. Keep archives off-host with encryption and controlled access.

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

If a step fails, treat the backup as incomplete. Diagnose the error and bring the service back online. Record the image tag or digest. Encrypt the configuration archive before storing it: `tar` produces a plaintext file. Include mounted secrets or recoverable versions from your secret manager. Preserve the internal secret, webhook and Connector encryption key, VAPID keys, OwlAuth settings, database credentials, and storage credentials. For S3, take a matching snapshot or copy of published objects, preserving object keys and checksum metadata.

## Restore and verify

Restore to a clean Compose project with distinct project and volume names. The manifests specify both names explicitly. Recreate the original database roles and their serving and migration privileges separately, since `pg_dump -Fc` covers one database. Restore the dump with `pg_restore --exit-on-error --single-transaction`, restore the payload volume or S3 snapshot, supply the matching secrets, and start OwlSpace with the recorded image. Follow the [complete isolated restore commands](https://github.com/owlfoundry/owlspace/blob/main/deploy/self-host/README.md#restore-to-a-blank-stack).

Check Core's `/readyz` for migration history and, where applicable, compatibility with the stored webhook key. Open a known Card to verify the data. Test the payload store by downloading a known file and comparing its SHA-256 checksum with the original. Refresh a Connector catalog to verify the restored credentials.

To rehearse with disposable data and isolated ports, run from a repository checkout with Docker, Bash, OpenSSL, and Python 3:

```bash
docker build --build-arg VCS_REF="$(git rev-parse HEAD)" -t owlspace-server:rehearsal .
scripts/docker/rehearse-self-host.sh owlspace-server:rehearsal
```

The rehearsal tests backup and restore, then replaces Core in a split deployment. Append `local` or `split` to run just one exercise. The local exercise removes the disposable source instance after backup and verifies the restore in a clean environment.

## Upgrade the database once

Back up first and check the version's migration notes. Migrations are forward-only. Apply a compatible schema expansion before replacing serving replicas; stop all older Cores before migrations their code cannot read. For v0.16.0, let active local work finish, stop all old Cores, and apply `20261230000001_agent_folders.sql`. Upgrade the Gateway and local CLI/daemon to match the new delivery protocol before resuming work. Existing local Agents start with their built-in work folders; reselect workspace folders in each Agent’s settings as needed. The Machine discovery lists and local files are preserved.

Run `owlspace-server --migrate-only` with a direct PostgreSQL connection in `OWLSPACE_MIGRATION_DATABASE_URL` (or its `_FILE` variant) and migration privileges. Serving replicas use the separate `OWLSPACE_DATABASE_URL`, which can use a transaction pooler, and `migration_mode = "verify"`. In split Compose, supply the `migrate` service settings through environment variables. The `verify` mode checks migration history. Check schema compatibility before running old and new versions together.

## Replace Core without dropping Gateway sockets

Use the following procedure for a compatible Core-only upgrade. Set the target image, then migrate and replace only Core from the split deployment directory:

```bash
(
  set -euo pipefail
  docker compose -f compose.split.yaml run --rm -T migrate
  docker compose -f compose.split.yaml up -d --wait --no-deps --force-recreate core
  curl --fail http://127.0.0.1:8080/api/browser/capabilities
)
```

Keep the same Gateway running to preserve Machine and browser sockets. Replacing the only Core briefly interrupts public HTTP and Core-mediated operations. To maintain HTTP availability for compatible rollouts, use a private health-aware Core load balancer, start and verify replacement capacity, and then drain old replicas. Verify the public capabilities endpoint through the Gateway as well as each Core's private readiness probe.
