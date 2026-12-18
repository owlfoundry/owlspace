#!/usr/bin/env bash
set -euo pipefail
scripts=$(dirname "$0")
alias_for() { bash "$scripts/preview-alias.sh" "$1"; }
left=$(alias_for feat/foo-bar)
right=$(alias_for feat/foo/bar)
[[ "$left" != "$right" && "$left" == "$(alias_for feat/foo-bar)" ]]
[[ "$left" != "$(alias_for feat/Foo-bar)" ]]
long=$(alias_for feat/a-branch-name-that-exceeds-the-maximum-preview-alias-length)
[[ "$long" =~ ^[a-z0-9][a-z0-9-]{36}[a-z0-9]$ ]]
truncated=$(alias_for feat/site-seo-p0-p1)
if [[ "$truncated" == *--* || ! "$truncated" =~ ^[a-z0-9][a-z0-9-]*-[0-9a-f]{20}$ || ${#truncated} -gt 38 ]]; then
  printf 'Invalid preview alias after truncation: %s\n' "$truncated" >&2
  exit 1
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export PATH="$tmp:$PATH" GITHUB_REPOSITORY=example/repo WORKER_NAME=test TTL_DAYS=7
export GITHUB_STEP_SUMMARY="$tmp/summary" CLOUDFLARE_ACCOUNT_ID=test CLOUDFLARE_API_TOKEN=test
export API_CALLS="$tmp/calls" ACTIVE_ALIAS="$right"
export OLD='2026-11-01T12:00:00Z' RECENT='2026-12-01T11:59:00Z'
export DAY_OLD='2026-11-30T12:00:00Z'
export HASH_ID=00000000000000000000000000000001 LEGACY_ID=00000000000000000000000000000002
export ORPHAN_ID=00000000000000000000000000000003 FRESH_ID=00000000000000000000000000000004
export HASH_URL="https://${ACTIVE_ALIAS}.preview.owlspace.app" LEGACY_URL='https://feat-foo-bar.preview.owlspace.app'
export REAL_DATE=$(command -v date)
cat > "$tmp/date" <<'STUB'
#!/usr/bin/env bash
if [[ "$*" == '-u +%s' ]]; then
  exec "$REAL_DATE" -u -d '2026-12-01T12:00:00Z' +%s
fi
exec "$REAL_DATE" "$@"
STUB
cat > "$tmp/timeout" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail
[[ "$1" == --kill-after=2s && "$2" == 20s && "$3" == gh ]]
if [[ "$MODE" == github-timeout ]]; then exit 124; fi
shift 2
exec "$@"
STUB
cat > "$tmp/gh" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail
case "$*" in
  'api --paginate repos/example/repo/branches --jq .[].name')
    printf '%s\n' branches >> "$API_CALLS"
    [[ "$MODE" != first-page ]] || exit 1
    echo main
    [[ "$MODE" != later-page ]] || exit 1
    case "$MODE" in
      publish-during-snapshot)
        if grep -Fxq 'list:1' "$API_CALLS"; then echo feat/foo/bar; fi
        ;;
      publish-during-recheck|recheck-failure)
        if [[ $(grep -c '^branches$' "$API_CALLS") == 2 ]]; then
          [[ "$MODE" != recheck-failure ]] || exit 1
          echo feat/foo/bar
        fi
        ;;
      deleted|delete-timeout|delete-redirect) echo feat/foo/bar-extra ;;
      *) echo feat/foo/bar ;;
    esac
    ;;
  'api --paginate -X GET repos/example/repo/deployments -f environment=site-preview -f ref=feat/foo/bar --jq .[].id')
    printf '%s\n' 1 2 3
    ;;
  'api --paginate --slurp repos/example/repo/deployments/'*'/statuses')
    id=${4%/statuses}
    case ${id##*/} in
      1) url=${LEGACY_URL}/ ;;
      2) url=$HASH_URL ;;
      3) url=''; [[ "$MODE" != ambiguous ]] || url=$LEGACY_URL ;;
      *) exit 35 ;;
    esac
    jq -nc --arg url "$url" '[[{id:10, created_at:"2026-12-01T00:00:00Z", state:"success", environment_url:$url}]]'
    ;;
  'api -X POST repos/example/repo/deployments/'*'/statuses -f state=inactive '*)
    id=${4%/statuses}
    echo "inactive:${id##*/}" >> "$API_CALLS"
    ;;
  *) exit 34 ;;
esac
STUB
cat > "$tmp/curl" <<'STUB'
#!/usr/bin/env bash
set -euo pipefail
[[ "$1" == -q && "$3" == --connect-timeout && "$4" == 5 && "$5" == --max-time && "$6" == 20 ]]
url=${!#}
preview() {
  jq -nc --arg id "$1" --arg slug "$2" --arg last "$3" --arg url "$4" \
    '{id:$id,slug:$slug,created_on:$last,updated_on:$last,deployed_on:$last,urls:[$url]}'
}
hash=$(preview "$HASH_ID" "$ACTIVE_ALIAS" "$DAY_OLD" "$HASH_URL")
legacy=$(preview "$LEGACY_ID" feat-foo-bar "$DAY_OLD" "$LEGACY_URL")
orphan=$(preview "$ORPHAN_ID" orphan "$DAY_OLD" https://orphan.preview.owlspace.app)
fresh=$(preview "$FRESH_ID" fresh "$RECENT" https://fresh.preview.owlspace.app)
case "$MODE" in
  legacy-expiry|ambiguous|revision-changed)
    legacy=$(preview "$LEGACY_ID" feat-foo-bar "$OLD" "$LEGACY_URL") ;;
esac
case "$url" in
  *'/previews?'*)
    page=${url#*&page=}; page=${page%%&*}
    echo "list:$page" >> "$API_CALLS"
    if [[ "$MODE" == cloud-page-failure ]]; then
      [[ "$page" == 1 ]] || exit 22
      jq -nc --argjson first "$orphan" '{success:true,result:[$first],result_info:{total_count:2}}'
      exit
    fi
    case "$MODE" in
      publish-during-snapshot|publish-during-recheck|recheck-failure|recreated|deleted) printf '%s\n' "$hash" ;;
      legacy-expiry|ambiguous|revision-changed) printf '%s\n' "$legacy" "$hash" ;;
      *) printf '%s\n' "$hash" "$legacy" "$orphan" "$fresh" ;;
    esac | jq -cs '{success:true,result:.,result_info:{total_count:length}}'
    ;;
  *'/previews/'*)
    id=${url##*/}
    [[ "$*" == *" -w "$'\n%{http_code}'" "* ]]
    if [[ "$*" == *' -X DELETE '* ]]; then
      echo "delete:$id" >> "$API_CALLS"
      case "$MODE" in
        delete-timeout) echo '{"success":true}'; exit 28 ;;
        delete-redirect) printf '\n302' ;;
        *) printf '{"success":true}\n200' ;;
      esac
    else
      echo "recheck:$id" >> "$API_CALLS"
      case "$MODE" in
        get-timeout) exit 28 ;;
        get-missing) printf '{"success":false}\n404'; exit ;;
        get-failed) printf '{"success":false}\n503'; exit ;;
      esac
      case "$id" in
        "$HASH_ID") echo "$hash" ;;
        "$LEGACY_ID")
          if [[ "$MODE" == revision-changed ]]; then
            jq --arg ts "$RECENT" '.deployed_on = $ts' <<< "$legacy"
          else
            echo "$legacy"
          fi
          ;;
        "$ORPHAN_ID") echo "$orphan" ;;
        *) exit 36 ;;
      esac | jq -c '{success:true,result:.}'
      printf '200'
    fi
    ;;
  *) exit 37 ;;
esac
STUB
chmod +x "$tmp/date" "$tmp/timeout" "$tmp/gh" "$tmp/curl"

run() {
  export MODE=$1
  shift
  : > "$API_CALLS"
  : > "$GITHUB_STEP_SUMMARY"
  bash "$scripts/sweep-previews.sh" "$@"
}
expect_no_calls() {
  if grep -Eq "$1" "$API_CALLS"; then
    echo "Unexpected mutation for $MODE:" >&2
    cat "$API_CALLS" >&2
    exit 1
  fi
}
expect_failure() {
  if run "$@" >"$tmp/output" 2>&1; then
    echo "Cleanup accepted failed $1 request" >&2
    exit 1
  fi
  expect_no_calls '^(delete|inactive):'
}
for mode in first-page later-page; do
  expect_failure "$mode"
  grep -q 'complete GitHub branch inventory' "$tmp/output"
  [[ $(cat "$API_CALLS") == $'list:1\nbranches' ]]
done
expect_failure cloud-page-failure
[[ $(cat "$API_CALLS") == $'list:1\nlist:2' ]]
expect_failure github-timeout
[[ $(cat "$API_CALLS") == 'list:1' ]]

expect_failure get-timeout feat/foo/bar
grep -q 'Could not look up Cloudflare preview' "$tmp/output"
expect_failure get-failed feat/foo/bar
grep -q 'HTTP 503' "$tmp/output"
run get-missing feat/foo/bar
expect_no_calls '^(delete|inactive):'
grep -q 'preview no longer exists' "$GITHUB_STEP_SUMMARY"

for mode in delete-timeout delete-redirect; do
  if run "$mode" feat/foo/bar >"$tmp/output" 2>&1; then
    echo "Cleanup accepted an unconfirmed deletion ($mode)" >&2
    exit 1
  fi
  [[ $(grep '^delete:' "$API_CALLS") == "delete:$HASH_ID" ]]
  expect_no_calls '^inactive:'
  grep -q 'not retrying or updating GitHub' "$tmp/output"
done

# A preview published between the old algorithm's two reads must be visible to the
# branch inventory, and a branch appearing after that inventory must be rechecked.
run publish-during-snapshot
[[ $(cat "$API_CALLS") == $'list:1\nbranches' ]]
run publish-during-recheck
[[ $(cat "$API_CALLS") == $'list:1\nbranches\n'"recheck:$HASH_ID"$'\nbranches' ]]
expect_failure recheck-failure
run success
[[ $(grep '^delete:' "$API_CALLS") == "delete:$ORPHAN_ID" ]]

# A delayed delete event for a reused ref must not delete the new preview.
run recreated feat/foo/bar
[[ $(cat "$API_CALLS") == $'list:1\n'"recheck:$HASH_ID"$'\nbranches' ]]
grep -q 'branch exists again' "$GITHUB_STEP_SUMMARY"
expect_failure first-page feat/foo/bar
run deleted feat/foo/bar
[[ $(grep '^delete:' "$API_CALLS") == "delete:$HASH_ID" ]]
[[ $(grep '^inactive:' "$API_CALLS") == inactive:2 ]]

# Both Deployments have the same ref: only the one linked to the deleted URL changes.
run legacy-expiry
[[ $(grep '^delete:' "$API_CALLS") == "delete:$LEGACY_ID" ]]
[[ $(grep '^inactive:' "$API_CALLS") == inactive:1 ]]
run ambiguous
[[ $(grep '^delete:' "$API_CALLS") == "delete:$LEGACY_ID" ]]
expect_no_calls '^inactive:'
run revision-changed
expect_no_calls '^(delete|inactive):'
grep -q 'preview changed since snapshot' "$GITHUB_STEP_SUMMARY"
printf 'Preview alias, inventory, race, and deployment status checks passed\n'
