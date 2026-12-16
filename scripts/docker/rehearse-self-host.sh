#!/usr/bin/env bash
set +x
set -euo pipefail
umask 077

image="${1:?usage: $0 IMAGE [all|local|split]}"
scenario="${2:-all}"
case "$scenario" in all|local|split) ;; *) printf 'Unknown rehearsal scenario\n' >&2; exit 2 ;; esac
scripts="$(cd -- "$(dirname -- "$0")" && pwd -P)"
deploy="$scripts/../../deploy/self-host"
docker image inspect "$image" >/dev/null

# Use our own config only, even on a host already running OwlSpace. Keep Docker
# context/auth settings so normal Docker CLI selection still works.
while IFS= read -r name; do
  case "$name" in OWLSPACE_*|POSTGRES_*|COMPOSE_*|RUST_LOG) unset "$name" ;; esac
done < <(compgen -e)

scratch="$(mktemp -d)"
run="owlspace-rehearse-$(openssl rand -hex 8)"
projects=()
project_resources() {
  local label="label=com.docker.compose.project=$1"
  docker ps -aq --filter "$label" &&
    docker volume ls -q --filter "$label" &&
    docker network ls -q --filter "$label"
}
cleanup() {
  local rc=$? failed=0 dir project remaining
  trap - EXIT INT TERM
  for dir in "${projects[@]}"; do
    project="$run-${dir##*/}"
    if ! remaining="$(project_resources "$project")"; then
      failed=1
    fi
    if [[ -n "$remaining" ]] && ! (cd "$dir" && docker compose -p "$project" down --volumes --remove-orphans); then
      failed=1
    fi
    if ! remaining="$(project_resources "$project")" || [[ -n "$remaining" ]]; then
      printf 'Could not confirm cleanup of project resources: %s\n' "$project" >&2
      failed=1
    fi
  done
  rm -rf -- "$scratch"
  if ((failed)); then exit 1; fi
  exit "$rc"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

loopback_port() {
  python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])'
}
base_config() {
  local port="$1" backend="${2:-local}"
  cp "$deploy/.env.example" .env
  cp "$deploy/owlspace.example.toml" owlspace.local.toml
  chmod 0644 owlspace.local.toml
  python3 - "$port" "$backend" <<'PYTHON'
from pathlib import Path
import sys

port, backend = sys.argv[1:]
env = Path(".env")
lines = []
for line in env.read_text(encoding="utf-8").splitlines():
    name, _, _ = line.partition("=")
    if name == "OWLSPACE_STORAGE_LOCAL_DIR" and backend == "s3":
        continue
    lines.append(f"OWLSPACE_PORT={port}" if name == "OWLSPACE_PORT" else line)
env.write_text("\n".join(lines) + "\n", encoding="utf-8")
PYTHON
  {
    printf 'OWLSPACE_IMAGE=%s\n' "$image"
    printf 'OWLSPACE_PUBLIC_ORIGIN=http://127.0.0.1:%s\n' "$port"
  } >> .env
}

prepare_local_fixture() {
  cp "$deploy/compose.yaml" compose.yaml
  cp "$scripts/self-host-rehearsal.py" fixture.py
  # The fixture reads a disposable credential separate from OwlSpace's keys.
  cat > compose.override.yaml <<'YAML'
services:
  fixture:
    image: python:3.12-slim
    command: ["python3", "/fixture.py", "connector-fixture"]
    volumes:
      - ./fixture.py:/fixture.py:ro
    environment:
      REHEARSAL_CONNECTOR_TOKEN:
    healthcheck:
      test: ["CMD", "python3", "-c", "import urllib.request; urllib.request.urlopen('http://127.0.0.1:8000/health', timeout=2)"]
      interval: 2s
      timeout: 3s
      retries: 15
YAML
}

rehearse_local() {
  local start="$scratch/local" restore="$scratch/restore" backup="$scratch/backup" port
  port="$(loopback_port)"
  mkdir "$start" "$restore" "$backup"
  (
    cd "$start"
    base_config "$port"
    prepare_local_fixture
    # Retain the demo DB password to exercise the literal copied quickstart.
    # Every operational key and password used by the test is disposable.
    {
      printf 'OWLSPACE_WEBHOOK_ENCRYPTION_KEY=%s\n' "$(openssl rand -base64 32 | tr '+/' '-_' | tr -d '=\n')"
      printf 'OWLSPACE_INTERNAL_SHARED_SECRET=%s\n' "$(openssl rand -hex 32)"
    } >> .env
  )
  export REHEARSAL_CONNECTOR_TOKEN="$(openssl rand -hex 32)"
  export REHEARSAL_OWNER_PASSWORD="$(openssl rand -hex 24)"
  projects+=("$start")
  (
    cd "$start"
    export COMPOSE_PROJECT_NAME="$run-local"
    docker compose config --quiet
    docker compose up -d --wait
    python3 "$scripts/self-host-rehearsal.py" local-write "$port" "$scratch/state.json"

    # The same quiesce, dump, archive, and restore commands as the runbook.
    docker compose stop owlspace
    docker compose exec -T postgres sh -ec 'pg_dump -Fc -U "$POSTGRES_USER" -d "$POSTGRES_DB"' > "$backup/database.dump"
    docker compose run --rm --no-deps -T --entrypoint tar owlspace \
      -C /var/lib/owlspace -cf - files > "$backup/payload.tar"
    tar -cf "$backup/config-and-keys.tar" .env owlspace.local.toml
    docker compose down --volumes --remove-orphans
    remaining="$(project_resources "$COMPOSE_PROJECT_NAME")"
    [[ -z "$remaining" ]]
  )
  projects+=("$restore")
  (
    cd "$restore"
    export COMPOSE_PROJECT_NAME="$run-restore"
    prepare_local_fixture
    tar -xpf "$backup/config-and-keys.tar"
    # Ensure the archive was the source of the credentials and server config.
    docker compose up -d --wait postgres
    docker compose exec -T postgres sh -ec 'pg_restore --exit-on-error --single-transaction -U "$POSTGRES_USER" -d "$POSTGRES_DB"' < "$backup/database.dump"
    docker compose run --rm --no-deps -T --entrypoint tar owlspace \
      -C /var/lib/owlspace -xf - < "$backup/payload.tar"
    docker compose up -d --wait
    python3 "$scripts/self-host-rehearsal.py" local-verify "$port" "$scratch/state.json"
  )
}

rehearse_split() {
  local dir="$scratch/split" port
  port="$(loopback_port)"
  mkdir "$dir"
  projects+=("$dir")
  (
    cd "$dir"
    export COMPOSE_PROJECT_NAME="$run-split"
    export REHEARSAL_OWNER_PASSWORD="$(openssl rand -hex 24)"
    base_config "$port" s3
    mv owlspace.local.toml owlspace-core.local.toml
    cp "$deploy/owlspace-gateway.example.toml" owlspace-gateway.local.toml
    chmod 0644 owlspace-gateway.local.toml
    cp "$deploy/compose.split.yaml" compose.yaml
    export ROOT_ACCESS_KEY="$(openssl rand -hex 16)"
    export ROOT_SECRET_KEY="$(openssl rand -hex 32)"
    export OWLSPACE_STORAGE_S3_ACCESS_KEY="$ROOT_ACCESS_KEY"
    export OWLSPACE_STORAGE_S3_SECRET_KEY="$ROOT_SECRET_KEY"
    {
      printf 'OWLSPACE_INTERNAL_SHARED_SECRET=%s\n' "$(openssl rand -hex 32)"
      printf 'OWLSPACE_STORAGE_S3_ENDPOINT=http://s3:7070\nOWLSPACE_STORAGE_S3_BUCKET=owlspace-files\n'
    } >> .env
    cat > compose.override.yaml <<'YAML'
services:
  s3:
    image: versity/versitygw:v1.9.0
    command: ["--port", ":7070", "posix", "/tmp"]
    environment:
      ROOT_ACCESS_KEY:
      ROOT_SECRET_KEY:
    ports:
      - "127.0.0.1::7070"
YAML
    docker compose config --quiet
    docker compose up -d --wait postgres s3
    s3_address="$(docker compose port s3 7070)"
    python3 "$scripts/self-host-rehearsal.py" s3-bucket "${s3_address##*:}"
    docker compose run --rm -T migrate
    docker compose up -d --wait
    python3 "$scripts/self-host-rehearsal.py" split "$port" "${s3_address##*:}"
  )
}

if [[ "$scenario" != split ]]; then rehearse_local; fi
if [[ "$scenario" != local ]]; then rehearse_split; fi
