import { useEffect, useState } from "react";
import { onIdentityCleared, queryClient, revalidateSession } from "./session";
import {
  refreshWorkspaceQueries,
  workspaceVisibilityRefresh,
} from "./realtime-policy";
import { startWorkspaceSocket } from "./workspace-socket";
import type { Scope } from "./workspace";

export const refreshWorkspace = (scope: Scope, topic?: string) =>
  refreshWorkspaceQueries(queryClient, scope, topic);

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
      unsubscribe();
      stop();
    };
  }, [org, workspace]);
  return state?.org === org && state?.workspace === workspace && state
    ? state
    : { reconnecting: false, interruptedAt: 0 };
}
