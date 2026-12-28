import {
  infiniteQueryOptions,
  queryOptions,
  skipToken,
  type InfiniteData,
  type QueryClient,
} from "@tanstack/react-query";
import {
  earlierHistoryCursor,
  laterHistoryCursor,
  type HistoryCursor,
  initialHistoryCursor,
  shareHistoryWindow,
} from "./channel-history";
import { channelApi, type DiscussionPath } from "./discussions";
import { api, queryClient, required, type Schema } from "./session";
import { utf8Size } from "./text-limits";
import { cardApi, workspaceKey, type Scope } from "./workspace";

const channelMessagesApi = `${channelApi}/messages` as const;
export const channelMessageApi = `${channelMessagesApi}/{message}` as const;
export const cardCommentsApi = `${cardApi}/comments` as const;
export const cardCommentApi = `${cardCommentsApi}/{comment}` as const;

type CardPath = Scope & { card: string };
const privateDiscussionRead = { clearOnAccessLoss: true };

export const channelHistoryOptions = (
  path: DiscussionPath,
  generation: number,
) =>
  infiniteQueryOptions({
    queryKey: workspaceKey(
      path,
      "channels",
      path.channel,
      "history",
      generation,
    ),
    meta: privateDiscussionRead,
    initialPageParam: initialHistoryCursor as HistoryCursor,
    queryFn: async ({ pageParam, signal }) => {
      const requestedAt = performance.now();
      return {
        ...required(
          await api.GET(channelMessagesApi, {
            params: { path, query: { ...pageParam, limit: 50 } },
            signal,
          }),
        ),
        requestedAt,
      };
    },
    structuralSharing: shareHistoryWindow,
    getPreviousPageParam: earlierHistoryCursor,
    getNextPageParam: laterHistoryCursor,
  });

// An acknowledgment can be displayed before history catches up, but it cannot
// move the history window or its pagination cursors.
export const channelAcknowledgments = (
  path: DiscussionPath,
  generation: number,
) =>
  queryOptions<Schema<"MessageSummary">[]>({
    queryKey: workspaceKey(
      path,
      "channels",
      path.channel,
      "acknowledgments",
      generation,
    ),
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
  const key = channelHistoryOptions(path, generation).queryKey;
  // A history read started before the PATCH can still contain the old revision.
  await client.cancelQueries({ queryKey: key, exact: true });
  checkAuthority();
  const bodyBytes = utf8Size(message.body);
  client.setQueryData<
    InfiniteData<Schema<"ChannelHistory"> & { requestedAt: number }>
  >(
    key,
    (history) =>
      history && {
        ...history,
        pages: history.pages.map((page) => ({
          ...page,
          messages: page.messages.map((entry) =>
            entry.id === message.id && entry.revision < message.revision
              ? {
                  ...message,
                  body_bytes: bodyBytes,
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
        })),
      },
  );
}

export const cardCommentsOptions = (path: CardPath, generation: number) =>
  infiniteQueryOptions({
    queryKey: workspaceKey(path, "cards", path.card, "comments", generation),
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
    queryKey: workspaceKey(
      path,
      "channels",
      path.channel,
      "attachments",
      path.message,
      generation,
    ),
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
    queryKey: workspaceKey(
      path,
      "cards",
      path.card,
      "attachments",
      path.comment,
      generation,
    ),
    meta: privateDiscussionRead,
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${cardCommentApi}/attachments`, {
          params: { path },
          signal,
        }),
      ),
  });
