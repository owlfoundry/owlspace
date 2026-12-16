import { useLayoutEffect, useMemo, useSyncExternalStore } from "react";
import { createCommentUploadOwner } from "../../api/comment-attachments";
import { useScopeGeneration } from "../../api/session";
import type { Scope } from "../../api/workspace";

export function useCardCommentUploads(
  scope: Scope,
  card: string,
  account: string,
  writable: boolean,
) {
  const generation = useScopeGeneration(scope);
  const owner = useMemo(createCommentUploadOwner, [
    scope.org,
    scope.workspace,
    card,
    account,
    generation,
    writable,
  ]);
  useLayoutEffect(() => owner.cancel, [owner]);
  return {
    run: owner.run,
    busy: useSyncExternalStore(owner.subscribe, owner.busy, owner.busy),
  };
}
