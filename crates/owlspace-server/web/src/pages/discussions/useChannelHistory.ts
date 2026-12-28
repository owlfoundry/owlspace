import { useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { useLayoutEffect, useRef, useState } from "react";
import {
  channelBrowseOptions,
  channelHistoryBlockOptions,
  channelHistoryOptions,
} from "../../api/discussion-queries";
import {
  historyBlock,
  historyEntries,
  type HistoryCursor,
} from "../../api/channel-history";
import type { DiscussionPath } from "../../api/discussions";
import { ApiError } from "../../api/session";
import { accessLost, readable } from "../../api/workspace";
import { useAction } from "../../components/ui/action";

export type VisibleMessages = { first: number; last: number };
type Position = { id: string } | { seq: number };

export function useChannelHistory(
  path: DiscussionPath,
  generation: number,
  messageId: string | null,
  visible: VisibleMessages | undefined,
  onAccessLoss: (_error: unknown) => void,
) {
  const queryClient = useQueryClient();
  const tailOptions = channelHistoryOptions(path, generation);
  const tail = useQuery({ ...tailOptions, refetchOnMount: false });
  const [browse, setBrowse] = useState<{
    link: string | null;
    selected?: Position | undefined;
    before: number[];
  }>();
  const paging = useAction();
  const windowVersion = useRef(0);
  useLayoutEffect(() => {
    windowVersion.current++;
  }, [messageId]);
  const selected =
    browse?.link === messageId
      ? browse.selected
      : messageId
        ? { id: messageId }
        : undefined;
  const before = browse?.link === messageId ? browse.before : [];
  const cursor: HistoryCursor =
    selected && "id" in selected
      ? { around_message_id: selected.id }
      : { after_seq: selected ? selected.seq - 1 : 0 };
  const seek = useQuery({
    ...channelBrowseOptions(path, generation, cursor),
    enabled: !!selected,
  });
  const beforeOptions = (seq: number) =>
    channelBrowseOptions(path, generation, { before_seq: seq });
  const earlier = useQueries({
    queries: before.map((seq) => ({ ...beforeOptions(seq), enabled: false })),
  });
  const missing =
    !!selected &&
    "id" in selected &&
    seek.error instanceof ApiError &&
    seek.error.status === 404;
  const active = selected && !missing ? readable(seek) : readable(tail);
  const base = [
    ...earlier.flatMap((page) => readable(page) ?? []),
    ...(active ? [active] : []),
  ];
  const original = historyEntries(base);
  const blocks = [...new Set(original.map(({ seq }) => historyBlock(seq)))];
  const inView = (seq: number) =>
    visible !== undefined &&
    historyBlock(seq) >= historyBlock(visible.first) &&
    historyBlock(seq) <= historyBlock(visible.last);
  const revisions = useQueries({
    queries: blocks.map((start) =>
      channelHistoryBlockOptions(path, generation, start, inView(start + 1)),
    ),
  });
  const present = new Set(original.map(({ seq }) => seq));
  const seekError = selected && !missing ? seek.error : null;
  const denied = [tail, seekError ? seek : undefined, ...revisions].find(
    (query) => accessLost(query?.error),
  );
  const error = denied?.error ?? tail.error ?? seekError;
  const revisionFor = (seq?: number) =>
    seq === undefined
      ? undefined
      : revisions[blocks.indexOf(historyBlock(seq))];
  async function refreshVisibleTail(
    options: { cancelRefetch: boolean },
    seq?: number,
  ) {
    const block = revisionFor(seq);
    const [latest, reviewed] = await Promise.all([
      tail.refetch(options),
      block?.refetch(options),
    ]);
    return {
      error: latest.error ?? reviewed?.error,
      data: latest.data && {
        requestedAt: Math.min(
          latest.data.requestedAt,
          reviewed?.data?.requestedAt ?? Infinity,
        ),
      },
    };
  }
  const rows = accessLost(error)
    ? []
    : historyEntries([
        ...base,
        ...revisions.flatMap((query) =>
          query.data
            ? [
                {
                  messages: query.data.messages.filter(({ seq }) =>
                    present.has(seq),
                  ),
                },
              ]
            : [],
        ),
      ]);
  const first = rows[0];
  const hasEarlier = (base[0]?.has_earlier ?? false) && !!first;
  async function loadEarlier() {
    if (!first || !hasEarlier || before.includes(first.seq)) return;
    const version = windowVersion.current;
    await paging.run(async () => {
      try {
        await queryClient.fetchQuery(beforeOptions(first.seq));
        if (version === windowVersion.current)
          setBrowse({
            link: messageId,
            selected,
            before: [first.seq, ...before],
          });
      } catch (error) {
        if (accessLost(error)) onAccessLoss(error);
        if (version === windowVersion.current) throw error;
      }
    });
  }
  function seekUnread(seq: number) {
    windowVersion.current++;
    paging.clear();
    setBrowse({ link: messageId, selected: { seq }, before: [] });
  }
  function jumpLatest() {
    windowVersion.current++;
    paging.clear();
    setBrowse({ link: null, before: [] });
    void queryClient.resetQueries({
      queryKey: tailOptions.queryKey,
      exact: true,
    });
  }
  return {
    tail,
    rows,
    hasEarlier,
    earlierPending: paging.pending,
    earlierError: paging.error,
    loadEarlier,
    selected: selected && !missing ? selected : undefined,
    selectedReady: !!selected && !!seek.data,
    missing,
    seeking: !!selected && seek.isPending,
    seekUnread,
    jumpLatest,
    error,
    retry: denied?.refetch ?? (tail.error ? tail.refetch : seek.refetch),
    inView,
    revisionFor,
    refreshVisibleTail,
    tailFresh:
      !tail.isFetching &&
      !tail.error &&
      !!tail.data &&
      !tail.data.has_more &&
      (!selected ||
        (active?.has_more === false &&
          active.messages.at(-1)?.seq === tail.data.messages.at(-1)?.seq)),
  };
}
