import { replaceEqualDeep, type InfiniteData } from "@tanstack/react-query";
import type { Schema } from "./session";

export type HistoryCursor =
  { before_seq: number } | { after_seq: number } | null;
type History = Pick<
  Schema<"ChannelHistory">,
  "messages" | "has_earlier" | "has_more"
>;

export const initialHistoryCursor: HistoryCursor = null;

export function earlierHistoryCursor(page: History): HistoryCursor | undefined {
  const first = page.messages[0];
  return page.has_earlier && first ? { before_seq: first.seq } : undefined;
}

// During refetch, TanStack rebuilds the loaded window forward from its oldest
// cursor. Even a backward page must be able to lead into the next forward page.
export function laterHistoryCursor(page: History): HistoryCursor | undefined {
  const last = page.messages.at(-1);
  return last ? { after_seq: last.seq } : undefined;
}

// Commit the fixed boundary with the first nonempty page, before any observer
// or WebSocket invalidation can schedule a refetch of the moving tail.
export function shareHistoryWindow(previous: unknown, incoming: unknown) {
  const window = incoming as InfiniteData<History, HistoryCursor>;
  const firstSeq = window.pages[0]?.messages[0]?.seq;
  const next =
    window.pageParams[0] === null && firstSeq !== undefined
      ? {
          ...window,
          pageParams: [
            { after_seq: firstSeq - 1 },
            ...window.pageParams.slice(1),
          ],
        }
      : window;
  return replaceEqualDeep(previous, next);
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

export function historyEntries(pages: History[]) {
  const entries = new Map<number, History["messages"][number]>();
  for (const { messages } of pages) {
    for (const message of messages) entries.set(message.seq, message);
  }
  return [...entries.values()].sort((first, second) => first.seq - second.seq);
}
