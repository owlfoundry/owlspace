import { queryOptions, skipToken } from "@tanstack/react-query";
import { keepChannelAcknowledgment } from "./discussion-queries";
import {
  refreshDiscussions,
  sendMessage,
  type DiscussionPath,
} from "./discussions";
import { ApiError, queryClient, type sessionProof } from "./session";
import { accessLost, workspaceKey } from "./workspace";
import type { MentionAnchor } from "../components/ui/mention-text";

export type OutboxEntry = Parameters<typeof sendMessage>[1] & {
  mentions: MentionAnchor[];
  proof: ReturnType<typeof sessionProof>;
  onDiscarded?: (() => void) | undefined;
  onSent?: (() => void) | undefined;
  startedAt?: number;
  sending?: boolean;
  failure?: { error: unknown; uncertain: boolean } | undefined;
};

type Outbox = { entries: OutboxEntry[]; epoch: number; canSend: boolean };
const replayWindow = 24 * 60 * 60 * 1000;

export const canReplay = ({ failure, startedAt }: OutboxEntry) =>
  failure?.uncertain === true &&
  startedAt != null &&
  Date.now() < startedAt + replayWindow;

// This local cache survives ordinary navigation, but shares the discussion's
// authority boundaries. It is neither persisted nor part of server history.
export const channelOutbox = (path: DiscussionPath, generation: number) =>
  queryOptions<Outbox>({
    queryKey: workspaceKey(
      path,
      "channels",
      path.channel,
      "outbox",
      generation,
    ),
    queryFn: skipToken,
    // Custom sends are not query fetches. Keep the queue through an attachment
    // upload and through the safe replay window even with no mounted composer.
    gcTime: Infinity,
  });

export function enqueueChannelMessage(
  path: DiscussionPath,
  generation: number,
  entry: OutboxEntry,
) {
  entry.proof();
  const { queryKey } = channelOutbox(path, generation);
  queryClient.setQueryData(queryKey, (value) => ({
    canSend: true,
    epoch: entry.body.expected_thread_epoch,
    entries: [...(value?.entries ?? []), entry],
  }));
  void drainChannelOutbox(path, generation);
}

export function retryChannelMessage(
  path: DiscussionPath,
  generation: number,
  entry: OutboxEntry,
) {
  if (!canReplay(entry)) return;
  const { queryKey } = channelOutbox(path, generation);
  queryClient.setQueryData(
    queryKey,
    (value) =>
      value && {
        ...value,
        entries: value.entries.map((item) =>
          item.key === entry.key && item.failure
            ? { ...item, failure: undefined }
            : item,
        ),
      },
  );
  void drainChannelOutbox(path, generation);
}

export function dismissChannelMessage(
  path: DiscussionPath,
  generation: number,
  entry: OutboxEntry,
) {
  const { queryKey } = channelOutbox(path, generation);
  const pending = queryClient
    .getQueryData(queryKey)
    ?.entries.find((item) => item.key === entry.key && item.failure);
  if (!pending) return;
  queryClient.setQueryData(
    queryKey,
    (value) =>
      value && {
        ...value,
        entries: value.entries.filter((item) => item.key !== pending.key),
      },
  );
  pending.onDiscarded?.();
  void drainChannelOutbox(path, generation);
}

export function releaseEmptyOutbox(path: DiscussionPath, generation: number) {
  const { queryKey } = channelOutbox(path, generation);
  queryClient.removeQueries({
    queryKey,
    exact: true,
    predicate: (query) =>
      query.getObserversCount() === 0 &&
      !queryClient.getQueryData(queryKey)?.entries.length,
  });
}

export async function drainChannelOutbox(
  path: DiscussionPath,
  generation: number,
) {
  const { queryKey: key } = channelOutbox(path, generation);
  const queue = queryClient.getQueryData(key);
  const head = queue?.entries[0];
  if (!queue || !head) {
    releaseEmptyOutbox(path, generation);
    return;
  }
  if (!queue.canSend || head.failure || head.sending) return;
  const attempt = {
    ...head,
    startedAt: head.startedAt ?? Date.now(),
    sending: true,
  };
  queryClient.setQueryData(key, {
    ...queue,
    entries: [{ ...attempt }, ...queue.entries.slice(1)],
  });

  const current = () =>
    queryClient.getQueryData(key)?.entries[0]?.key === attempt.key;
  const check = () => {
    if (!current())
      throw new DOMException("The discussion changed", "AbortError");
    attempt.proof();
  };
  const finish = (failure?: OutboxEntry["failure"]) => {
    queryClient.setQueryData(key, (value) => {
      if (!value || value.entries[0]?.key !== attempt.key) return value;
      const rest = value.entries.slice(1);
      return {
        ...value,
        entries: failure
          ? [{ ...attempt, failure, sending: false }, ...rest]
          : rest,
      };
    });
  };
  try {
    check();
    if (!head.startedAt && attempt.body.expected_thread_epoch !== queue.epoch)
      throw new ApiError(409, "stale_thread_epoch");
    const result = await sendMessage(path, attempt, check);
    check();
    keepChannelAcknowledgment(path, generation, result);
    finish();
    attempt.onSent?.();
    void refreshDiscussions(path);
    void drainChannelOutbox(path, generation);
  } catch (error) {
    if (!current()) return;
    // A stale session/cache must not be recreated. A request already handed to
    // the server may nevertheless have committed and appear on a future read.
    try {
      attempt.proof();
    } catch {
      finish({ error, uncertain: attempt.posted === true });
      return;
    }
    finish({
      error,
      // A replay may still hit an authority check before learning the outcome.
      uncertain:
        (head.posted === true || attempt.posted === true) &&
        (!(error instanceof ApiError) ||
          error.status >= 500 ||
          accessLost(error)),
    });
    if (
      accessLost(error) ||
      (error instanceof ApiError && error.status === 409)
    )
      void refreshDiscussions(path);
  }
}
