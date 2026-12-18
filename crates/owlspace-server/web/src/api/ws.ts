import { useEffect, useState } from "react";
import { onIdentityCleared, queryClient, revalidateSession } from "./session";
import {
  coalesceRecovery,
  reconnectDelay,
  refreshWorkspaceQueries,
  workspaceVisibilityRefresh,
} from "./realtime-policy";
import type { Scope } from "./workspace";

export const refreshWorkspace = (scope: Scope, topic?: string) =>
  refreshWorkspaceQueries(queryClient, scope, topic);

export function useWorkspaceSocket(
  org: string | undefined,
  workspace: string | undefined,
) {
  const [state, setState] = useState<{ workspace: string; online: boolean }>();
  useEffect(() => {
    if (!org || !workspace) return;
    const scope = { org, workspace };
    let stopped = false;
    let socket: WebSocket | undefined;
    let timer: number | undefined;
    let attempt = 0;
    function status(online: boolean) {
      setState({ workspace: scope.workspace, online });
    }
    const visibility = workspaceVisibilityRefresh(
      queryClient,
      scope,
      () => !stopped,
    );
    let catchUpFiles = false;
    const recover = coalesceRecovery(async () => {
      try {
        const current = await revalidateSession();
        const hasWorkspace = current?.organizations.some(
          (organization) =>
            organization.organization_id === org &&
            organization.workspaces.some(
              (entry) =>
                entry.workspace_id === workspace &&
                entry.lifecycle !== "deleted",
            ),
        );
        if (hasWorkspace && !stopped) {
          if (catchUpFiles) {
            catchUpFiles = false;
            void visibility.files();
          }
          void visibility.domains("workspace");
        }
      } catch {
        /* Preserve the last authorized snapshot while offline. */
      }
    });
    function recoverTransport(urgent = false) {
      catchUpFiles = true;
      void recover(urgent);
    }
    function connect() {
      if (stopped || socket) return;
      const url = new URL("/api/browser/ws", window.location.origin);
      url.protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
      url.searchParams.set("workspace_id", scope.workspace);
      const current = new WebSocket(url);
      socket = current;
      current.onopen = () => {
        if (stopped) return;
        const reconnecting = attempt > 0;
        attempt = 0;
        status(true);
        recoverTransport(reconnecting);
      };
      current.onmessage = ({ data }: MessageEvent<unknown>) => {
        if (stopped || typeof data !== "string") return;
        try {
          const hint: unknown = JSON.parse(data);
          if (
            typeof hint === "object" &&
            hint &&
            "scope" in hint &&
            typeof hint.scope === "string"
          ) {
            if (hint.scope === "organization" || hint.scope === "workspace") {
              void visibility.files();
              void recover(true);
            } else if (hint.scope === "channels") void visibility.channels();
            else void refreshWorkspace(scope, hint.scope);
          }
        } catch {
          /* Transport heartbeats carry no invalidation. */
        }
      };
      current.onclose = () => {
        if (stopped) return;
        socket = undefined;
        status(false);
        recoverTransport();
        const delay = reconnectDelay(attempt++);
        timer = window.setTimeout(connect, delay);
      };
    }
    function focus() {
      recoverTransport();
    }
    function online() {
      window.clearTimeout(timer);
      connect();
      recoverTransport();
    }
    function offline() {
      status(false);
    }
    function stop() {
      stopped = true;
      window.clearTimeout(timer);
      if (socket) {
        socket.onopen = socket.onclose = socket.onmessage = null;
        socket.close();
      }
    }
    const unsubscribe = onIdentityCleared(stop);
    connect();
    window.addEventListener("focus", focus);
    window.addEventListener("online", online);
    window.addEventListener("offline", offline);
    return () => {
      unsubscribe();
      stop();
      window.removeEventListener("focus", focus);
      window.removeEventListener("online", online);
      window.removeEventListener("offline", offline);
    };
  }, [org, workspace]);
  return state !== undefined && state.workspace === workspace && !state.online;
}
