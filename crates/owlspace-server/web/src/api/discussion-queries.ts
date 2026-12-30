import {
  infiniteQueryOptions,
  queryOptions,
  skipToken,
  type QueryClient,
} from "@tanstack/react-query";
import {
  historyBlockSize,
  refreshChannelTail,
  type HistoryCursor,
  type HistoryPage,
} from "./channel-history";
import { channelApi, channelOptions, type DiscussionPath } from "./discussions";
import { api, ApiError, queryClient, required, type Schema } from "./session";
import { utf8Size } from "./text-limits";
import { cardApi, workspaceKey, type Scope } from "./workspace";

const channelMessagesApi = `${channelApi}/messages` as const;
export const channelMessageApi = `${channelMessagesApi}/{message}` as const;
export const cardCommentsApi = `${cardApi}/comments` as const;
export const cardCommentApi = `${cardCommentsApi}/{comment}` as const;

type CardPath = Scope & { card: string };
const privateDiscussionRead = { clearOnAccessLoss: true };

export async function fetchChannelHistory(
  path: DiscussionPath,
  signal: AbortSignal,
  cursor?: HistoryCursor,
  limit = 50,
): Promise<HistoryPage> {
  const requestedAt = performance.now();
  return {
    ...required(
      await api.GET(channelMessagesApi, {
        params: { path, query: { ...cursor, limit } },
        signal,
      }),
    ),
    requestedAt,
  };
}

export const channelHistoryKey = (path: DiscussionPath, generation: number) =>
  workspaceKey(path, "channels", "history", {
    ownerId: path.channel,
    generation,
    mode: "tail",
  });

export const channelHistoryOptions = (
  path: DiscussionPath,
  generation: number,
) => {
  const key = channelHistoryKey(path, generation);
  return queryOptions({
    queryKey: key,
    meta: privateDiscussionRead,
    queryFn: ({ client, signal }): Promise<HistoryPage> =>
      refreshChannelTail(client.getQueryData<HistoryPage>(key), (cursor) =>
        fetchChannelHistory(path, signal, cursor),
      ),
  });
};

export const channelHistoryBlockOptions = (
  path: DiscussionPath,
  generation: number,
  start: number,
  enabled: boolean,
) =>
  queryOptions({
    queryKey: workspaceKey(path, "channels", "history", {
      ownerId: path.channel,
      generation,
      mode: "block",
      start,
    }),
    meta: privateDiscussionRead,
    enabled,
    staleTime: Infinity,
    queryFn: async ({ signal }) => {
      const end = start + historyBlockSize;
      const first = await fetchChannelHistory(
        path,
        signal,
        { after_seq: start },
        historyBlockSize,
      );
      const rows = [...first.messages];
      let next = first.next_after_seq;
      // The byte budget can split a single fixed range into multiple pages.
      while (next != null && next < end) {
        const page = await fetchChannelHistory(
          path,
          signal,
          { after_seq: next },
          end - next,
        );
        rows.push(...page.messages);
        next = page.next_after_seq;
      }
      return {
        messages: rows.filter(({ seq }) => seq <= end),
        requestedAt: first.requestedAt,
      };
    },
  });

export const channelBrowseOptions = (
  path: DiscussionPath,
  generation: number,
  cursor: HistoryCursor,
) =>
  queryOptions({
    queryKey: workspaceKey(path, "channels", "history", {
      ownerId: path.channel,
      generation,
      mode: "browse",
      cursor,
    }),
    ...("around_message_id" in cursor ? {} : { meta: privateDiscussionRead }),
    queryFn: async ({ client, signal }) => {
      try {
        return await fetchChannelHistory(path, signal, cursor);
      } catch (error) {
        // A link can be missing even when the channel and its draft are still
        // accessible. Let the detail query decide whether to clear private data.
        if (
          "around_message_id" in cursor &&
          error instanceof ApiError &&
          error.status === 404
        )
          await client.fetchQuery({ ...channelOptions(path), staleTime: 0 });
        throw error;
      }
    },
    staleTime: Infinity,
  });

// An acknowledgment can be displayed before history catches up, but it cannot
// move the history window or its pagination cursors.
export const channelAcknowledgments = (
  path: DiscussionPath,
  generation: number,
) =>
  queryOptions<Schema<"MessageSummary">[]>({
    queryKey: workspaceKey(path, "channels", "acknowledgments", {
      ownerId: path.channel,
      generation,
    }),
    queryFn: skipToken,
  });

export function keepChannelAcknowledgment(
  path: DiscussionPath,
  generation: number,
  result: Schema<"MessageMutation">,
) {
  const message = result.message;
  if (
    !message ||
    message.id !== result.id ||
    message.channel_id !== path.channel
  )
    return;
  const key = channelAcknowledgments(path, generation).queryKey;
  queryClient.setQueryData(
    key,
    (entries: Schema<"MessageSummary">[] | undefined) => [
      ...(entries ?? []).filter(({ id }) => id !== message.id),
      { ...message, body_bytes: utf8Size(message.body), body_truncated: false },
    ],
  );
}

export async function applyChannelMessageEdit(
  client: QueryClient,
  path: DiscussionPath & { message: string },
  generation: number,
  result: Schema<"MessageMutation">,
  checkAuthority: () => unknown,
) {
  const message = result.message;
  if (message?.id !== path.message || message.channel_id !== path.channel)
    return;
  checkAuthority();
  const filters = {
    queryKey: workspaceKey(path, "channels", "history", {
      ownerId: path.channel,
      generation,
    }),
  };
  await client.cancelQueries(filters);
  checkAuthority();
  client.setQueriesData<Pick<HistoryPage, "messages">>(
    filters,
    (page) =>
      page && {
        ...page,
        messages: page.messages.map((entry) =>
          entry.id === message.id && entry.revision < message.revision
            ? {
                ...message,
                body_bytes: utf8Size(message.body),
                body_truncated: false,
                mention_deliveries:
                  message.mention_deliveries ??
                  entry.mention_deliveries?.filter(({ agent_id }) =>
                    message.mentioned_agent_ids.includes(agent_id),
                  ) ??
                  [],
              }
            : entry,
        ),
      },
  );
}

export const cardCommentsOptions = (path: CardPath, generation: number) =>
  infiniteQueryOptions({
    queryKey: workspaceKey(path, "cards", "comments", {
      ownerId: path.card,
      generation,
    }),
    meta: privateDiscussionRead,
    initialPageParam: "",
    queryFn: async ({ pageParam, signal }) =>
      required(
        await api.GET(cardCommentsApi, {
          params: { path, query: pageParam ? { cursor: pageParam } : {} },
          signal,
        }),
      ),
    getNextPageParam: (page) => page.next_cursor ?? undefined,
  });

export const messageAttachmentsOptions = (
  path: DiscussionPath & { message: string },
  generation: number,
) =>
  queryOptions({
    queryKey: workspaceKey(path, "channels", "attachments", {
      ownerId: path.channel,
      entryId: path.message,
      generation,
    }),
    meta: privateDiscussionRead,
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${channelMessageApi}/attachments`, {
          params: { path },
          signal,
        }),
      ),
  });

export const commentAttachmentsOptions = (
  path: CardPath & { comment: string },
  generation: number,
) =>
  queryOptions({
    queryKey: workspaceKey(path, "cards", "attachments", {
      ownerId: path.card,
      entryId: path.comment,
      generation,
    }),
    meta: privateDiscussionRead,
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${cardCommentApi}/attachments`, {
          params: { path },
          signal,
        }),
      ),
  });
