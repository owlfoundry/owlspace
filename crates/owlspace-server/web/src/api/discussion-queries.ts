import { infiniteQueryOptions, queryOptions } from "@tanstack/react-query";
import { channelApi, type DiscussionPath } from "./discussions";
import { api, required } from "./session";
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
    initialPageParam: 0,
    queryFn: async ({ pageParam, signal }) =>
      required(
        await api.GET(channelMessagesApi, {
          params: { path, query: { after_seq: pageParam, limit: 50 } },
          signal,
        }),
      ),
    getNextPageParam: (page) => page.next_after_seq ?? undefined,
  });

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
