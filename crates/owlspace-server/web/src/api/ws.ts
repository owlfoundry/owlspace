import type { QueryKey } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { onIdentityCleared, queryClient, revalidateSession } from "./session";
import type { Scope } from "./workspace";

function inWorkspace(key: QueryKey, { org, workspace }: Scope) {
  if (key[0] === "cloud-binding") return key[1] === org && key[3] === workspace;
  if (key[0] === "workspace") return key[1] === org && key[2] === workspace;
  const path = key[1];
  if (typeof path === "object" && path !== null)
    return (
      "org" in path &&
      path.org === org &&
      "workspace" in path &&
      path.workspace === workspace
    );
  return (
    key[1] === org &&
    (key[2] === workspace || key[0] === "organization-machines")
  );
}

export function refreshWorkspace(scope: Scope, topic?: string) {
  if (topic === "workspace" || topic === "channels") {
    // A membership change may make cached detail and history unreadable.
    queryClient.removeQueries({
      type: "inactive",
      predicate: ({ queryKey: key }) =>
        inWorkspace(key, scope) &&
        key[0] === "workspace" &&
        key[3] === "channels" &&
        key.length > 4,
    });
  }
  return queryClient.invalidateQueries({
    predicate: ({ queryKey: key }) => {
      if (!inWorkspace(key, scope)) return false;
      if (!topic || topic === "workspace") return true;
      if (topic === "inbox")
        return key[0] === "workspace" && key[3] === "inbox";
      if (topic === "channels")
        return (
          key[0] === "workspace" &&
          ["channels", "cards", "files", "roster"].includes(String(key[3]))
        );
      if (topic.startsWith("board:")) {
        // Card projections can change without a Card revision (parent progress,
        // task observation). One cross-board list also feeds the Card picker.
        return (
          key[0] === "workspace" &&
          (key[3] === "cards" ||
            key[3] === "boards" ||
            key[3] === "channels" ||
            key[3] === "files" ||
            (key[3] === "board" && key[4] === topic.slice(6)))
        );
      }
      return key[0] === "workspace" ? key[3] === topic : topic === "fleet";
    },
  });
}

export function useWorkspaceSocket(org: string, workspace: string) {
  const [state, setState] = useState<{ workspace: string; online: boolean }>();
  useEffect(() => {
    const scope = { org, workspace };
    let stopped = false;
    let socket: WebSocket | undefined;
    let timer: number | undefined;
    let attempt = 0;
    function status(online: boolean) {
      setState({ workspace, online });
    }
    async function recover() {
      try {
        if ((await revalidateSession()) && !stopped)
          await refreshWorkspace(scope, "workspace");
      } catch {
        /* Preserve the last authorized snapshot while offline. */
      }
    }
    function connect() {
      if (stopped || socket) return;
      const url = new URL("/api/browser/ws", window.location.origin);
      url.protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
      url.searchParams.set("workspace_id", workspace);
      const current = new WebSocket(url);
      socket = current;
      current.onopen = () => {
        if (stopped) return;
        attempt = 0;
        status(true);
        void recover();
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
            if (hint.scope === "organization") void recover();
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
        void recover();
        const delay = Math.min(30_000, 500 * 2 ** Math.min(attempt++, 6));
        timer = window.setTimeout(connect, delay);
      };
    }
    function focus() {
      void recover();
    }
    function online() {
      window.clearTimeout(timer);
      connect();
      void recover();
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
  return state?.workspace === workspace && !state.online;
}
