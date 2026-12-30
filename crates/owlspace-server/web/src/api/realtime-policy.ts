import {
  isDiscussionBodyQuery,
  isLocalChannelState,
} from "./discussion-projection.ts";
import {
  isFleetAuthorityQuery,
  queryAuthorityScope,
} from "./runtime-authority.ts";
import {
  boardEventQueries,
  chatFilesAccess,
  chatFilesKey,
  isChatFilesQuery,
  isDiscussionDetail,
  isTransientRefreshError,
  workspaceDomains,
  type Scope,
} from "./workspace-cache.ts";
import type { Schema } from "./session";
import type { QueryClient } from "@tanstack/react-query";
import { workspaceKey, type AppQueryKey } from "./query-keys.ts";

export function workspaceEventQuery(
  key: AppQueryKey,
  scope: Scope,
  topic?: string,
) {
  const owner = queryAuthorityScope(key);
  const [descriptor] = key;
  if (
    !owner ||
    owner.org !== scope.org ||
    (owner.workspace && owner.workspace !== scope.workspace)
  )
    return false;
  if (topic === "workspace" && descriptor.realtime === "organization-files")
    return false;
  if (!topic || topic === "organization" || topic === "workspace") return true;
  if (topic === "agent-context") return descriptor.domain === "agent-context";
  if (topic === "channels")
    return workspaceDomains(
      key,
      scope,
      "channels",
      "channel-policy",
      "cards",
      "files",
      "roster",
    );
  if (topic.startsWith("board:"))
    return boardEventQueries(key, scope, topic.slice(6));
  if (topic === "fleet") return isFleetAuthorityQuery(key);
  return workspaceDomains(key, scope, topic);
}

async function refreshWorkspaceDomains(
  client: QueryClient,
  scope: Scope,
  topic?: string,
) {
  const historyMode = ([key]: AppQueryKey) =>
    key.domain === "channels" && key.resource === "history"
      ? key.params?.mode
      : undefined;
  client.removeQueries({
    type: "inactive",
    predicate: (query) => {
      const { queryKey } = query;
      if (query.getObserversCount() > 0) return false;
      // A prepend subscribes to its fixed browse page only after the GET.
      if (
        historyMode(queryKey) === "browse" &&
        query.state.fetchStatus === "fetching"
      )
        return false;
      return (
        (isDiscussionBodyQuery(queryKey) &&
          workspaceEventQuery(queryKey, scope, topic)) ||
        ((topic === "organization" ||
          topic === "workspace" ||
          topic === "channels") &&
          isDiscussionDetail(queryKey, scope) &&
          !isLocalChannelState(queryKey))
      );
    },
  });
  const matching = (key: AppQueryKey) =>
    !isChatFilesQuery(key, scope) && workspaceEventQuery(key, scope, topic);
  const commentDependency = ([key]: AppQueryKey) => {
    if (key.domain !== "cards" || !key.params) return;
    const { ownerId, entryId, generation, revision } = key.params;
    if (
      ownerId === undefined ||
      entryId === undefined ||
      generation === undefined
    )
      return;
    if (key.resource === "attachments") return { ownerId, entryId, generation };
    if (key.resource === "discussion-detail" && typeof revision === "number")
      return { ownerId, entryId, generation, revision };
  };
  // Invalidation joins a GET with no cached data, and doesn’t refetch
  // offscreen blocks. Cancel those older reads before marking them stale.
  await client.cancelQueries({
    fetchStatus: "fetching",
    predicate: ({ queryKey, state }) => {
      const mode = historyMode(queryKey);
      return (
        (mode === "block" || (mode === "tail" && state.data === undefined)) &&
        matching(queryKey)
      );
    },
  });
  await client.invalidateQueries({
    predicate: ({ queryKey }) =>
      matching(queryKey) &&
      !commentDependency(queryKey) &&
      historyMode(queryKey) !== "browse",
  });
  // Revalidate children after loading the list: a comment can have a new
  // revision or be deleted while its previous observers are still mounted.
  await client.invalidateQueries({
    predicate: ({ queryKey }) => {
      const child = commentDependency(queryKey);
      if (!child || !matching(queryKey)) return false;
      const { ownerId, entryId, generation, revision } = child;
      const summaries = client.getQueryData<{ pages: Schema<"CommentPage">[] }>(
        workspaceKey(scope, "cards", "comments", { ownerId, generation }),
      );
      return (
        summaries?.pages.some((page) =>
          page.items.some(
            (entry) =>
              entry.id === entryId &&
              !entry.deleted_at &&
              (revision === undefined || entry.revision === revision),
          ),
        ) ?? false
      );
    },
  });
  return !client
    .getQueryCache()
    .findAll({
      type: "active",
      predicate: ({ queryKey }) => matching(queryKey),
    })
    .some((query) => isTransientRefreshError(query.state.error));
}

export async function refreshWorkspaceQueries(
  client: QueryClient,
  scope: Scope,
  topic?: string,
) {
  const [filesOk, domainsOk] = await Promise.all([
    workspaceEventQuery(chatFilesKey(scope), scope, topic)
      ? chatFilesAccess(client, scope).refresh()
      : true,
    refreshWorkspaceDomains(client, scope, topic),
  ]);
  return filesOk !== false && domainsOk !== false;
}

export function workspaceVisibilityRefresh(
  client: QueryClient,
  scope: Scope,
  isCurrent: () => boolean,
) {
  const files = chatFilesAccess(client, scope);
  const domains = queueVisibilityRefresh(async (topic) =>
    isCurrent() ? refreshWorkspaceDomains(client, scope, topic) : true,
  );
  return {
    files: files.refresh,
    domains,
    channels: async () => {
      const [filesOk, domainsOk] = await Promise.all([
        files.refresh(),
        domains("channels"),
      ]);
      return filesOk !== false && domainsOk !== false;
    },
  };
}

export function reconnectDelay(attempt: number, random = Math.random) {
  const ceiling = Math.min(30_000, 500 * 2 ** Math.min(attempt, 6));
  return Math.round(ceiling * (0.5 + 0.5 * random()));
}

export function coalesceRecovery(
  job: (_urgent: boolean) => Promise<void>,
  now = Date.now,
) {
  let pending: Promise<void> | undefined;
  let lastFinished = -Infinity;
  let repeat = false;
  return function recover(urgent = false): Promise<void> {
    if (pending) {
      if (urgent) repeat = true;
      return pending;
    }
    if (!urgent && now() - lastFinished < 750) return Promise.resolve();
    pending = Promise.resolve().then(async () => {
      try {
        let runUrgent = urgent;
        do {
          repeat = false;
          await job(runUrgent);
          runUrgent = repeat;
        } while (repeat);
      } finally {
        lastFinished = now();
        pending = undefined;
      }
    });
    return pending;
  };
}

type VisibilityTopic = "channels" | "workspace" | "organization";
const visibilityPriority: Record<VisibilityTopic, number> = {
  channels: 1,
  workspace: 2,
  organization: 3,
};
export function queueVisibilityRefresh(
  job: (_topic: VisibilityTopic) => Promise<boolean | void>,
) {
  let next: VisibilityTopic | undefined;
  let running: Promise<boolean> | undefined;
  return (topic: VisibilityTopic) => {
    if (!next || visibilityPriority[topic] > visibilityPriority[next])
      next = topic;
    running ??= Promise.resolve().then(async () => {
      let ok = true;
      try {
        while (next) {
          const current = next;
          next = undefined;
          if ((await job(current)) === false) ok = false;
        }
        return ok;
      } finally {
        running = undefined;
      }
    });
    return running;
  };
}
