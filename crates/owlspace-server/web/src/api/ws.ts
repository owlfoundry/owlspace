import { useEffect, useRef, useState } from "react";
import { onIdentityCleared, queryClient, revalidateSession } from "./session";
import {
  refreshWorkspaceQueries,
  workspaceVisibilityRefresh,
} from "./realtime-policy";
import {
  FOCUS_REVALIDATE_MIN_AGE_MS,
  startWorkspaceSocket,
} from "./workspace-socket";
import type { Scope } from "./workspace";

let activeWorkspaceSockets = 0;

export const refreshWorkspace = (scope: Scope, topic?: string) =>
  refreshWorkspaceQueries(queryClient, scope, topic);

export function useStandaloneForegroundRecovery(
  authenticated: boolean | undefined,
) {
  const lastSyncedAt = useRef(0);
  useEffect(() => {
    lastSyncedAt.current = Date.now();
  }, [authenticated]);
  useEffect(() => {
    let inFlight = false;
    const maybeRecover = () => {
      if (
        inFlight ||
        activeWorkspaceSockets > 0 ||
        document.visibilityState !== "visible" ||
        !navigator.onLine ||
        Date.now() - lastSyncedAt.current < FOCUS_REVALIDATE_MIN_AGE_MS
      )
        return;
      inFlight = true;
      const recheckSession =
        authenticated !== undefined
          ? revalidateSession()
          : Promise.resolve(null);
      void recheckSession
        .then(() => {
          lastSyncedAt.current = Date.now();
          return queryClient.invalidateQueries({
            refetchType: "active",
            predicate: (query) =>
              query.isStale() && query.queryKey[0] !== "session",
          });
        })
        .catch(() => {
          /* Retry on the next foreground transition. */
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
  }, [authenticated]);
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
