#!/usr/bin/env bash
set -euo pipefail

TARGET_BRANCH=${1:-}
TTL_DAYS=${TTL_DAYS:-7}
[[ "$TTL_DAYS" =~ ^[1-9][0-9]*$ ]] || { echo "Invalid ttl_days: $TTL_DAYS" >&2; exit 1; }
NOW_EPOCH=$(date -u +%s)
CUTOFF_EPOCH=$((NOW_EPOCH - TTL_DAYS * 86400))
# Leave a new or redeployed preview time to appear in GitHub's branch inventory.
ORPHAN_CUTOFF_EPOCH=$((NOW_EPOCH - 15 * 60))
PREVIEW_API="https://api.cloudflare.com/client/v4/accounts/${CLOUDFLARE_ACCOUNT_ID}/workers/workers/${WORKER_NAME}/previews"
alias_script=$(dirname "$0")/preview-alias.sh

cloudflare() {
  curl -q -sS --connect-timeout 5 --max-time 20 -H "Authorization: Bearer ${CLOUDFLARE_API_TOKEN}" "$@"
}

github_api() {
  # Bound the entire gh invocation, including pagination.
  timeout --kill-after=2s 20s gh api "$@"
}

branch_inventory() {
  local branches
  # GitHub can emit a partial list before failing on a later page.
  if ! branches=$(github_api --paginate "repos/${GITHUB_REPOSITORY}/branches" --jq '.[].name') || [[ -z "$branches" ]]; then
    echo "Cannot clean previews without a complete GitHub branch inventory" >&2
    return 1
  fi
  printf '%s\n' "$branches"
}

index_branches() {
  local -n aliases=$1
  local branch hashed alias_name legacy digest
  aliases=()
  while IFS= read -r branch; do
    hashed=$(bash "$alias_script" "$branch")
    # Current branches own previously published legacy aliases until their TTL expires.
    legacy=$(printf '%s' "$branch" | LC_ALL=C tr '[:upper:]' '[:lower:]' | LC_ALL=C sed -E 's/[^a-z0-9]+/-/g; s/^-+//; s/-+$//')
    if [[ ${#legacy} -gt 38 ]]; then
      digest=$(printf '%s' "$branch" | sha256sum)
      legacy="${legacy:0:31}-${digest:0:6}"
    fi
    for alias_name in "$hashed" "$legacy"; do
      [[ -n "$alias_name" ]] || continue
      if [[ ${aliases[$alias_name]+present} && ${aliases[$alias_name]} != "$branch" ]]; then
        aliases["$alias_name"]='' # Live, but no unique branch for deployment status updates.
      else
        aliases["$alias_name"]="$branch"
      fi
    done
  done <<< "$2"
}

# Snapshot before checking branches. Enumerate all pages before any deletion, using
# slug order so a new deployment cannot move an entry to a different page by age.
PREVIEWS='[]'
expected_total=-1
for (( page=1; ; page++ )); do
  resp=$(cloudflare -f "$PREVIEW_API?per_page=100&page=$page&order_by=slug&order=asc")
  total=$(jq -er '.result_info.total_count | select(type == "number" and . >= 0 and floor == .)' <<< "$resp")
  rows=$(jq -ce 'select(.success == true) | .result | select(type == "array")' <<< "$resp")
  if (( page == 1 )); then expected_total=$total; fi
  PREVIEWS=$(jq -c --argjson rows "$rows" '. + $rows' <<< "$PREVIEWS")
  count=$(jq 'length' <<< "$PREVIEWS")
  if (( total != expected_total || count > total )) || [[ "$rows" == '[]' && "$count" != "$total" ]]; then
    echo 'Incomplete Cloudflare preview inventory' >&2
    exit 1
  fi
  if (( count == total )); then break; fi
done
ROWS=$(jq -cr '
  if (unique_by(.slug) | length) != length then error("duplicate preview slug") else .[] end
  | if (.slug | test("^[a-z0-9-]+$")) and (.id | test("^[0-9a-f]{32}$"))
       and ([.created_on, .updated_on, (.deployed_on // .updated_on)] | all(type == "string" and length > 0))
    then . else error("invalid preview metadata") end
' <<< "$PREVIEWS")

declare -A ACTIVE=() RECHECKED=()
if [[ -n "$TARGET_BRANCH" ]]; then
  target_slug=$(bash "$alias_script" "$TARGET_BRANCH")
else
  branches=$(branch_inventory)
  index_branches ACTIVE "$branches"
fi

preview_revision() {
  jq -ce '[.id, .slug, .created_on, .updated_on, .deployed_on]'
}

delete_preview() {
  local response
  response=$(cloudflare -w $'\n%{http_code}' -X DELETE "$PREVIEW_API/$1") || return 1
  case ${response##*$'\n'} in
    200) jq -e '.success == true' <<< "${response%$'\n'*}" >/dev/null ;;
    204) return 0 ;;
    *) echo "Cloudflare DELETE returned HTTP ${response##*$'\n'}" >&2; return 1 ;;
  esac
}

# GitHub's native preview environment has no slug in the deployment record.
# Match its status's exact environment URL to a route of the deleted preview.
deactivate_deployment() {
  local branch=$1 preview=$2 reason=$3 ids id statuses
  local -a matches=()
  [[ -n "$branch" ]] || return 0
  ids=$(github_api --paginate -X GET "repos/${GITHUB_REPOSITORY}/deployments" \
    -f environment=site-preview -f ref="$branch" --jq '.[].id') || return 1
  for id in $ids; do
    [[ "$id" =~ ^[0-9]+$ ]] || return 1
    statuses=$(github_api --paginate --slurp "repos/${GITHUB_REPOSITORY}/deployments/${id}/statuses") || return 1
    if jq -e --argjson preview "$preview" '
      flatten | sort_by(.created_at, .id) | last as $latest
      | $latest.state == "success"
        and ($latest.environment_url | type == "string" and length > 0)
        and any($preview.urls[]; rtrimstr("/") == ($latest.environment_url | rtrimstr("/")))
    ' <<< "$statuses" >/dev/null; then
      matches+=("$id")
    else
      # Only exit 1 is an ordinary no-match; malformed status data must not guess.
      [[ $? == 1 ]] || return 1
    fi
  done
  if (( ${#matches[@]} == 1 )); then
    github_api -X POST "repos/${GITHUB_REPOSITORY}/deployments/${matches[0]}/statuses" \
      -f state=inactive -f description="Cloudflare preview removed ($reason)." >/dev/null
  fi
}

TOTAL_CHECKED=0 TOTAL_DELETED=0 TOTAL_KEPT=0 TOTAL_ABSENT=0
SUMMARY_ROWS=()
while IFS= read -r preview; do
  [[ -n "$preview" ]] || continue
  slug=$(jq -r '.slug' <<< "$preview")
  [[ -z "$TARGET_BRANCH" || "$slug" == "$target_slug" ]] || continue
  id=$(jq -r '.id' <<< "$preview")
  timestamps=$(jq -r '.created_on, .updated_on, (.deployed_on // .updated_on)' <<< "$preview")
  activity=0
  while IFS= read -r ts; do
    epoch=$(date -u -d "$ts" +%s)
    if (( epoch > activity )); then activity=$epoch; fi
  done <<< "$timestamps"
  last_ts=$(date -u -d "@$activity" +%FT%TZ)
  TOTAL_CHECKED=$((TOTAL_CHECKED + 1))
  reason='' branch='' action=kept

  if [[ -n "$TARGET_BRANCH" ]]; then
    branch=$TARGET_BRANCH
    reason='branch deleted'
  elif [[ ! ${ACTIVE[$slug]+present} ]]; then
    if (( activity < ORPHAN_CUTOFF_EPOCH )); then reason='orphaned (branch deleted)'; fi
  elif (( activity < CUTOFF_EPOCH )); then
    branch=${ACTIVE[$slug]}
    reason="expired (>${TTL_DAYS}d inactive)"
  fi

  if [[ -n "$reason" ]]; then
    # The jobs share a write queue. Re-read by immutable ID as well, so an older
    # snapshot cannot delete a replaced alias or a more recent revision.
    if ! response=$(cloudflare -w $'\n%{http_code}' "$PREVIEW_API/$id"); then
      echo "Could not look up Cloudflare preview '$slug'; leaving it untouched" >&2
      exit 1
    fi
    status=${response##*$'\n'}
    if [[ "$status" == 404 ]]; then
      action=absent reason='preview no longer exists'
    elif [[ "$status" != 200 ]]; then
      echo "Could not look up Cloudflare preview '$slug' (HTTP $status); leaving it untouched" >&2
      exit 1
    else
      current=$(jq -ce 'select(.success == true) | .result | select(type == "object")' <<< "${response%$'\n'*}")
      current_revision=$(preview_revision <<< "$current")
      snapshot_revision=$(preview_revision <<< "$preview")
    fi
    if [[ "$action" == absent ]]; then
      : # Nothing to delete or deactivate.
    elif [[ "$current_revision" != "$snapshot_revision" ]]; then
      reason='preview changed since snapshot'
    else
      # Recheck branch ownership last; branch refs can change outside the write queue.
      can_delete=true
      if [[ -n "$TARGET_BRANCH" ]]; then
        branches=$(branch_inventory)
        if grep -Fxq -- "$TARGET_BRANCH" <<< "$branches"; then
          can_delete=false reason='branch exists again'
        fi
      elif [[ ! ${ACTIVE[$slug]+present} ]]; then
        branches=$(branch_inventory)
        index_branches RECHECKED "$branches"
        if [[ ${RECHECKED[$slug]+present} ]]; then
          can_delete=false reason='branch now owns preview'
        fi
      fi
      if [[ "$can_delete" == true ]]; then
        if ! delete_preview "$id"; then
          echo "Could not confirm deletion of Cloudflare preview '$slug'; not retrying or updating GitHub" >&2
          exit 1
        fi
        action=deleted
        if ! deactivate_deployment "$branch" "$current" "$reason"; then
          echo "Could not deactivate a matching GitHub deployment for '$slug'" >&2
        fi
      fi
    fi
  fi

  case "$action" in
    deleted) TOTAL_DELETED=$((TOTAL_DELETED + 1)) ;;
    absent) TOTAL_ABSENT=$((TOTAL_ABSENT + 1)) ;;
    kept) TOTAL_KEPT=$((TOTAL_KEPT + 1)) ;;
  esac
  SUMMARY_ROWS+=("| \`$slug\` | $action | ${reason:-active or recently updated} | \`$last_ts\` |")
done <<< "$ROWS"

{
  echo "### Site Preview Cleanup (TTL: ${TTL_DAYS}d)"
  echo
  echo "- **Checked:** $TOTAL_CHECKED"
  echo "- **Deleted:** $TOTAL_DELETED"
  echo "- **Already absent:** $TOTAL_ABSENT"
  echo "- **Kept:** $TOTAL_KEPT"
  if (( ${#SUMMARY_ROWS[@]} )); then
    echo
    echo '| Preview Slug | Action | Reason | Last Activity |'
    echo '| --- | --- | --- | --- |'
    printf '%s\n' "${SUMMARY_ROWS[@]}"
  fi
} >> "$GITHUB_STEP_SUMMARY"
