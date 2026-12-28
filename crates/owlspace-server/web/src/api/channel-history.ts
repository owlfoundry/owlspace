import type { Schema } from "./session";

export type HistoryCursor =
  | { before_seq: number }
  | { after_seq: number }
  | { around_message_id: string };
export type HistoryPage = Schema<"ChannelHistory"> & { requestedAt: number };
export type MessageRow = Schema<"MessageSummary">;

// Only server pages belong here. A receipt is a display overlay, not evidence
// that the sequences between its position and the loaded tail were fetched.
export async function refreshChannelTail(
  previous: HistoryPage | undefined,
  fetchPage: (_cursor?: HistoryCursor) => Promise<HistoryPage>,
): Promise<HistoryPage> {
  const boundary = previous?.messages.at(-1)?.seq;
  if (!previous || boundary === undefined) return fetchPage();
  let page = await fetchPage({ after_seq: boundary });
  const requestedAt = page.requestedAt;
  const appended = [...page.messages];
  while (page.has_more && page.next_after_seq != null) {
    page = await fetchPage({ after_seq: page.next_after_seq });
    appended.push(...page.messages);
  }
  return {
    ...page,
    has_earlier: previous.has_earlier,
    requestedAt,
    messages: [...previous.messages, ...appended],
  };
}

export const historyBlockSize = 50;
export function historyBlock(seq: number) {
  return Math.floor((seq - 1) / historyBlockSize) * historyBlockSize;
}

export function acknowledgedHistory(
  history: readonly Schema<"MessageSummary">[],
  acknowledged: readonly Schema<"MessageSummary">[],
) {
  if (!acknowledged.length) return history;
  const entries = new Map(history.map((entry) => [entry.id, entry]));
  for (const entry of acknowledged) {
    if ((entries.get(entry.id)?.revision ?? -1) < entry.revision)
      entries.set(entry.id, entry);
  }
  return [...entries.values()].sort((first, second) => first.seq - second.seq);
}

export function historyEntries(
  pages: ReadonlyArray<Pick<HistoryPage, "messages">>,
) {
  const entries = new Map<number, MessageRow>();
  for (const { messages } of pages) {
    for (const message of messages) {
      if ((entries.get(message.seq)?.revision ?? -1) <= message.revision)
        entries.set(message.seq, message);
    }
  }
  return [...entries.values()].sort((first, second) => first.seq - second.seq);
}
