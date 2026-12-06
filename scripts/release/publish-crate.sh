#!/usr/bin/env bash
set -euo pipefail

manifest="${1:-}"
expected_version="${2:-}"
if [[ -z "$manifest" || ! -f "$manifest" || -z "$expected_version" ]]; then
  printf 'usage: %s <Cargo.toml> <expected-release-version>\n' "$0" >&2
  exit 2
fi

read -r package version < <(
  awk '
    /^\[package\]$/ { in_package = 1; next }
    /^\[/ { in_package = 0 }
    in_package && /^name = / {
      name = $0
      sub(/^[^"]*"/, "", name)
      sub(/".*$/, "", name)
    }
    in_package && /^version = / {
      version = $0
      sub(/^[^"]*"/, "", version)
      sub(/".*$/, "", version)
    }
    END { print name, version }
  ' "$manifest"
)

if [[ -z "$package" || -z "$version" ]]; then
  printf 'failed to read package name and version from %s\n' "$manifest" >&2
  exit 1
fi
if [[ "$version" == "0.0.0-dev" ]]; then
  printf 'refusing to publish development sentinel for %s\n' "$package" >&2
  exit 1
fi
if [[ "$version" != "$expected_version" ]]; then
  printf 'manifest version %s for %s differs from expected release version %s\n' \
    "$version" "$package" "$expected_version" >&2
  exit 1
fi

user_agent="owlspace-release (https://github.com/owlfoundry/owlspace)"
metadata_file="$(mktemp)"
trap 'rm -f "$metadata_file"' EXIT

check_crates_io() {
  curl --silent --show-error \
    --user-agent "$user_agent" \
    --output "$metadata_file" \
    --write-out '%{http_code}' \
    "https://crates.io/api/v1/crates/${package}/${version}"
}

status="$(check_crates_io)"
case "$status" in
  200)
    cargo package --locked --allow-dirty --no-verify --manifest-path "$manifest"
    archive="target/package/${package}-${version}.crate"
    local_checksum="$(sha256sum "$archive" | awk '{print $1}')"
    published_checksum="$(python3 -c \
      'import json, sys; print(json.load(sys.stdin)["version"]["checksum"])' \
      < "$metadata_file")"
    if [[ "$local_checksum" != "$published_checksum" ]]; then
      printf 'published %s %s checksum does not match this source package\n' \
        "$package" "$version" >&2
      exit 1
    fi
    printf '%s %s is already published on crates.io with the expected checksum\n' \
      "$package" "$version"
    exit 0
    ;;
  404)
    ;;
  *)
    printf 'crates.io returned HTTP %s while checking %s %s\n' \
      "$status" "$package" "$version" >&2
    exit 1
    ;;
esac

: "${CARGO_REGISTRY_TOKEN:?CARGO_REGISTRY_TOKEN is required to publish}"

# Retry boundedly to absorb crates.io sparse-index propagation lag after an
# upstream workspace crate (for example owlspace-types) was just published.
max_attempts=6
for attempt in $(seq 1 "$max_attempts"); do
  if cargo publish --locked --allow-dirty --manifest-path "$manifest"; then
    break
  fi
  if [[ "$attempt" -eq "$max_attempts" ]]; then
    printf 'failed to publish %s %s after %s attempts\n' "$package" "$version" "$max_attempts" >&2
    exit 1
  fi
  sleep_seconds="$((attempt * 10))"
  printf 'publish attempt %s for %s %s failed (possibly awaiting crates.io index propagation); retrying in %ss\n' \
    "$attempt" "$package" "$version" "$sleep_seconds" >&2
  sleep "$sleep_seconds"
done

# Wait until crates.io API reports the newly published version before downstream crates run.
for _ in $(seq 1 24); do
  if [[ "$(check_crates_io)" == "200" ]]; then
    printf 'verified %s %s is visible on crates.io\n' "$package" "$version"
    exit 0
  fi
  sleep 5
done

printf 'published %s %s but crates.io API did not reflect it within 120s\n' "$package" "$version" >&2
exit 1
