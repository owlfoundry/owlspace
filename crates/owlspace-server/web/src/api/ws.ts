import { useEffect, useRef, useState } from "react";
import { onIdentityCleared, queryClient, revalidateSession } from "./session";
import {
  refreshWorkspaceQueries,
  workspaceVisibilityRefresh,
} from "./realtime-policy";
import { isTransientRefreshError } from "./workspace-cache";
import {
  FOCUS_REVALIDATE_MIN_AGE_MS,
  startWorkspaceSocket,
} from "./workspace-socket";
import type { Scope } from "./workspace";

let activeWorkspaceSockets = 0;

export const refreshWorkspace = (scope: Scope, topic?: string) =>
  refreshWorkspaceQueries(queryClient, scope, topic);

export function useStandaloneForegroundRecovery() {
  const lastSyncedAt = useRef<number | undefined>(undefined);
  const lastAttemptAt = useRef(-Infinity);
  const lastFailed = useRef(false);
  useEffect(() => {
    lastSyncedAt.current ??= Date.now();
    let inFlight = false;
    const hasActiveTransientError = () =>
      queryClient
        .getQueryCache()
        .findAll({ type: "active" })
        .some((query) => isTransientRefreshError(query.state.error));
    const maybeRecover = () => {
      const now = Date.now();
      const needsRetry = lastFailed.current || hasActiveTransientError();
      if (
        inFlight ||
        activeWorkspaceSockets > 0 ||
        document.visibilityState !== "visible" ||
        !navigator.onLine ||
        (needsRetry
          ? now - lastAttemptAt.current < 750
          : lastSyncedAt.current !== undefined &&
            now - lastSyncedAt.current < FOCUS_REVALIDATE_MIN_AGE_MS)
      )
        return;
      inFlight = true;
      lastAttemptAt.current = now;
      void revalidateSession()
        .then(async () => {
          await queryClient.invalidateQueries({
            refetchType: "active",
            predicate: (query) => {
              const [key] = query.queryKey;
              return (
                key.domain !== "session" &&
                (query.isStale() || isTransientRefreshError(query.state.error))
              );
            },
          });
          if (hasActiveTransientError()) {
            lastFailed.current = true;
            return;
          }
          lastFailed.current = false;
          lastSyncedAt.current = Date.now();
        })
        .catch(() => {
          lastFailed.current = true;
        })
        .finally(() => {
          inFlight = false;
        });
    };
    window.addEventListener("focus", maybeRecover);
    document.addEventListener("visibilitychange", maybeRecover);
    window.addEventListener("online", maybeRecover);
    return () => {
      window.removeEventListener("focus", maybeRecover);
      document.removeEventListener("visibilitychange", maybeRecover);
      window.removeEventListener("online", maybeRecover);
    };
  }, []);
}

export function useWorkspaceSocket(
  org: string | undefined,
  workspace: string | undefined,
) {
  const [state, setState] = useState<{
    org: string;
    workspace: string;
    reconnecting: boolean;
    interruptedAt: number;
  }>();
  useEffect(() => {
    if (!org || !workspace) return;
    activeWorkspaceSockets += 1;
    const scope = { org, workspace };
    const stop = startWorkspaceSocket(workspace, {
      async revalidate() {
        const current = await revalidateSession();
        return (
          current?.organizations.some(
            (organization) =>
              organization.organization_id === org &&
              organization.workspaces.some(
                (entry) =>
                  entry.workspace_id === workspace &&
                  entry.lifecycle !== "deleted",
              ),
          ) ?? false
        );
      },
      status: (reconnecting) => {
        const now = performance.now();
        setState((previous) => ({
          ...scope,
          reconnecting,
          interruptedAt: reconnecting
            ? Infinity
            : previous?.org === org && previous.workspace === workspace
              ? previous.reconnecting
                ? now
                : previous.interruptedAt
              : 0,
        }));
      },
      refresh: (topic) => refreshWorkspace(scope, topic),
      observe: (isCurrent) =>
        workspaceVisibilityRefresh(queryClient, scope, isCurrent),
    });
    const unsubscribe = onIdentityCleared(stop);
    return () => {
      activeWorkspaceSockets = Math.max(0, activeWorkspaceSockets - 1);
      unsubscribe();
      stop();
    };
  }, [org, workspace]);
  return state?.org === org && state?.workspace === workspace && state
    ? state
    : { reconnecting: false, interruptedAt: 0 };
}
