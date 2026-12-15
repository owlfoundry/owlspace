#!/usr/bin/env bash
set -euo pipefail

image="${1:?usage: $0 IMAGE [EXPECTED_VERSION]}"
expected_version="${2:-}"
suffix="${RANDOM}-$$"
network="owlspace-smoke-${suffix}"
database_container="owlspace-smoke-postgres-${suffix}"
server_container="owlspace-smoke-server-${suffix}"
postgres_image="${OWLSPACE_SMOKE_POSTGRES_IMAGE:-postgres:17-bookworm}"
config_dir="$(mktemp -d)"

# shellcheck disable=SC2317
cleanup() {
  docker rm --force "$server_container" "$database_container" >/dev/null 2>&1 || true
  docker network rm "$network" >/dev/null 2>&1 || true
  rm -rf "$config_dir"
}
trap cleanup EXIT

for attempt in 1 2 3; do
  if docker pull "$postgres_image" >/dev/null; then
    break
  fi
  if [[ "$attempt" == 3 ]]; then
    printf 'failed to pull smoke-test PostgreSQL image after %s attempts: %s\n' "$attempt" "$postgres_image" >&2
    exit 1
  fi
  sleep "$((attempt * 2))"
done

if [[ -n "$expected_version" ]]; then
  actual_version="$(docker run --rm "$image" --version)"
  if [[ "$actual_version" != "owlspace-server ${expected_version}" ]]; then
    printf 'unexpected server --version output: expected %q, got %q\n' \
      "owlspace-server ${expected_version}" "$actual_version" >&2
    exit 1
  fi
fi

docker network create "$network" >/dev/null
docker run --detach \
  --name "$database_container" \
  --network "$network" \
  --network-alias postgres \
  --env POSTGRES_DB=owlspace \
  --env POSTGRES_USER=owlspace \
  --env POSTGRES_PASSWORD=owlspace_smoke \
  "$postgres_image" >/dev/null

for _ in {1..60}; do
  if docker exec "$database_container" \
    pg_isready --host 127.0.0.1 --username owlspace --dbname owlspace >/dev/null 2>&1; then
    break
  fi
  sleep 1
done
if ! docker exec "$database_container" \
  pg_isready --host 127.0.0.1 --username owlspace --dbname owlspace >/dev/null 2>&1; then
  printf 'smoke-test PostgreSQL did not become ready\n' >&2
  docker logs "$database_container" >&2
  exit 1
fi

# The migration container receives only a direct URL; the serving container only
# receives the mounted TOML and verifies the baseline using the runtime URL.
docker run --rm --network "$network" --read-only \
  --env OWLSPACE_MIGRATION_DATABASE_URL=postgresql://owlspace:owlspace_smoke@postgres:5432/owlspace \
  "$image" --migrate-only

applied="$(docker exec "$database_container" psql -U owlspace -d owlspace -Atc \
  'SELECT count(*) FROM _sqlx_migrations WHERE success')"
if [[ ! "$applied" =~ ^[1-9][0-9]*$ ]]; then
  printf 'expected at least one successful Core migration, got %q\n' "$applied" >&2
  exit 1
fi

cat > "$config_dir/owlspace.toml" <<'TOML'
database_url = "postgresql://owlspace:owlspace_smoke@postgres:5432/owlspace"

[server]
mode = "core"
bind = "0.0.0.0:8080"
TOML
chmod 0644 "$config_dir/owlspace.toml"

docker run --detach \
  --name "$server_container" \
  --network "$network" \
  --read-only \
  --tmpfs /tmp \
  --mount "type=bind,source=$config_dir/owlspace.toml,target=/etc/owlspace/config.toml,readonly" \
  "$image" --config /etc/owlspace/config.toml >/dev/null

pid_one=""
for _ in {1..30}; do
  if pid_one="$(docker exec "$server_container" sh -c 'cat /proc/1/comm' 2>/dev/null)"; then
    break
  fi
  sleep 1
done
if [[ "$pid_one" != "tini" ]]; then
  printf 'server image must run under tini as PID 1: %s (got %q)\n' "$image" "$pid_one" >&2
  docker logs "$server_container" >&2
  exit 1
fi

uid="$(docker exec "$server_container" id -u)"
if [[ "$uid" != "10001" ]]; then
  printf 'server image must run as non-root UID 10001: %s (got %s)\n' "$image" "$uid" >&2
  exit 1
fi

license_path=/usr/share/licenses/owlspace/LICENSE
if ! docker exec "$server_container" grep -q "GNU AFFERO GENERAL PUBLIC LICENSE" "$license_path"; then
  printf 'server image must include the OwlSpace AGPLv3 license: %s\n' "$image" >&2
  exit 1
fi

for command in cargo rustc node npm pnpm; do
  if docker exec "$server_container" sh -c "command -v $command" >/dev/null 2>&1; then
    printf 'runtime image must not contain build tool %s: %s\n' "$command" "$image" >&2
    exit 1
  fi
done
if docker exec "$server_container" test -e /workspace; then
  printf 'runtime image must not contain the build workspace: %s\n' "$image" >&2
  exit 1
fi

ready=false
for _ in {1..60}; do
  if [[ "$(docker inspect --format '{{.State.Running}}' "$server_container")" != "true" ]]; then
    break
  fi
  if docker exec "$server_container" \
    curl --max-time 2 --fail --silent --show-error http://127.0.0.1:8080/healthz | jq -e '.mode == "core"' >/dev/null \
    && docker exec "$server_container" \
      curl --max-time 2 --fail --silent --show-error http://127.0.0.1:8080/readyz >/dev/null 2>&1 \
    && docker exec "$server_container" \
      curl --max-time 2 --fail --silent --show-error http://127.0.0.1:8080/api/browser/capabilities | jq -e '.tenancy_mode == "single_organization"' >/dev/null \
    && docker exec "$server_container" \
      curl --max-time 2 --fail --silent --show-error http://127.0.0.1:8080/api/machine/capabilities | jq -e '.tenancy_mode == "single_organization"' >/dev/null; then
    ready=true
    break
  fi
  sleep 1
done

if [[ "$ready" != true ]]; then
  printf 'server image did not become ready: %s\n' "$image" >&2
  docker logs "$server_container" >&2
  exit 1
fi

docker stop --time 5 "$server_container" >/dev/null
exit_code="$(docker inspect --format '{{.State.ExitCode}}' "$server_container")"
if [[ "$exit_code" != 0 ]]; then
  printf 'server image did not drain cleanly after tini forwarded SIGTERM: %s (exit %s)\n' \
    "$image" "$exit_code" >&2
  docker logs "$server_container" >&2
  exit 1
fi
printf 'server image migrations, mounted config, probes, capabilities, tini, non-root, and shutdown checks passed: %s\n' "$image"
