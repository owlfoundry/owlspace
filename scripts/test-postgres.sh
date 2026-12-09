#!/bin/sh
# Run the workspace tests against one disposable PostgreSQL 17 instance.
set -eu

export OWLSPACE_REQUIRE_DOCKER=1
if [ "${OWLSPACE_TEST_POSTGRES_URL+x}" = x ]; then
    exec "$@"
fi

# Keep the initdb settings aligned with rust.yml and tests/integration/common/mod.rs.
container=$(docker run --rm --detach \
    --label org.owlspace.test-postgres=workspace \
    --publish 127.0.0.1::5432 \
    --tmpfs /var/lib/postgresql/data \
    --env POSTGRES_USER=owlspace \
    --env POSTGRES_HOST_AUTH_METHOD=trust \
    --env 'POSTGRES_INITDB_ARGS=--no-sync -c fsync=off -c synchronous_commit=off -c full_page_writes=off -c wal_level=minimal -c max_wal_senders=0 -c track_counts=off -c autovacuum=off -c max_connections=300' \
    postgres:17-bookworm)
trap 'docker rm -f "$container" >/dev/null' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

address=$(docker port "$container" 5432/tcp)
export OWLSPACE_TEST_POSTGRES_URL="postgres://owlspace@${address}/postgres"
"$@"
