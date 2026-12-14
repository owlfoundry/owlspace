export function draftLocked(pending: boolean, conflicted = false) {
  return pending || conflicted;
}
