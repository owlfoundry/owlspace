import type { QueryClient } from "@tanstack/react-query";

export type Scope = { org: string; workspace: string };
export const workspaceKey = (
  scope: Scope,
  ...parts: (string | number | boolean | null)[]
) => ["workspace", scope.org, scope.workspace, ...parts] as const;

export const keyStartsWith = (
  key: readonly unknown[],
  prefix: readonly unknown[],
) => prefix.every((entry, index) => key[index] === entry);

export const chatFilesKey = (scope: Scope, view?: string) =>
  workspaceKey(scope, "files", "chat", ...(view === undefined ? [] : [view]));
// Reauthorize every loaded cursor page while retaining the pagination depth.
export function visibleChatFiles<T extends { pages: { generation: number }[] }>(
  query: { data: T | undefined; isRefetching: boolean; isError: boolean },
  generation: number,
) {
  if (
    !query.isRefetching &&
    !query.isError &&
    query.data?.pages.every((page) => page.generation === generation)
  )
    return query.data;
}
export const isChatFilesQuery = (key: readonly unknown[], scope: Scope) =>
  keyStartsWith(key, chatFilesKey(scope));

export function isTransientRefreshError(error: unknown): boolean {
  if (error == null) return false;
  if (
    typeof error === "object" &&
    "name" in error &&
    error.name === "AbortError"
  ) {
    return false;
  }
  if (
    typeof error === "object" &&
    "status" in error &&
    (error.status === 403 || error.status === 404)
  ) {
    return false;
  }
  return true;
}

function createChatFilesAccess(client: QueryClient, scope: Scope) {
  const filters = { queryKey: chatFilesKey(scope) };
  let generation = 0;
  let running: Promise<boolean> | undefined;
  const listeners = new Set<() => void>();
  const snapshot = () => generation;
  const subscribe = (notify: () => void) => {
    listeners.add(notify);
    return () => listeners.delete(notify);
  };
  function refresh() {
    generation++;
    listeners.forEach((notify) => notify());
    client.removeQueries({ ...filters, type: "inactive" });
    running ??= Promise.resolve().then(async () => {
      try {
        let started: number;
        do {
          // An initial load or pagination may already be running. Join only
          // attachment reads, then refetch all pages at the latest generation.
          const existing = client.getQueryCache().findAll({
            ...filters,
            type: "active",
            predicate: (query) => query.state.fetchStatus !== "idle",
          });
          if (existing.length)
            await Promise.allSettled(existing.map((query) => query.promise));
          started = generation;
          await client.invalidateQueries(filters, { cancelRefetch: false });
        } while (started !== generation);
        return !client
          .getQueryCache()
          .findAll({ ...filters, type: "active" })
          .some((query) => isTransientRefreshError(query.state.error));
      } finally {
        running = undefined;
      }
    });
    return running;
  }
  return { snapshot, subscribe, refresh };
}

const chatFilesScopes = new WeakMap<
  QueryClient,
  Map<string, ReturnType<typeof createChatFilesAccess>>
>();
export function chatFilesAccess(client: QueryClient, scope: Scope) {
  let workspaces = chatFilesScopes.get(client);
  if (!workspaces) chatFilesScopes.set(client, (workspaces = new Map()));
  const key = JSON.stringify(chatFilesKey(scope));
  let state = workspaces.get(key);
  if (!state)
    workspaces.set(key, (state = createChatFilesAccess(client, scope)));
  return state;
}
export const isDiscussionDetail = (key: readonly unknown[], scope: Scope) =>
  keyStartsWith(key, workspaceKey(scope, "channels")) && key.length > 4;

export function workspaceDomains(
  key: readonly unknown[],
  scope: Scope,
  ...domains: string[]
) {
  return domains.some((domain) =>
    keyStartsWith(key, workspaceKey(scope, domain)),
  );
}

export const boardEventQueries = (
  key: readonly unknown[],
  scope: Scope,
  board: string,
) =>
  workspaceDomains(key, scope, "cards", "boards", "channels", "files") ||
  keyStartsWith(key, workspaceKey(scope, "board", board));
