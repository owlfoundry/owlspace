import type { Schema } from "./session";

export const inboxCategories = [
  "needs_action",
  "mention",
  "system",
  "update",
] as const;
export type Category = (typeof inboxCategories)[number];
export type Notice = Schema<"InboxNotice">;
export type InboxAction = "read" | "done" | "reopen";

export function inboxView(params: URLSearchParams) {
  const tab = params.get("tab");
  const archived = tab === "done";
  return {
    archived,
    unreadOnly: !archived && params.get("unread") === "1",
    legacySection: inboxCategories.find((category) => category === tab),
  };
}

export function defaultSectionOpen(
  category: Category,
  {
    unreadOnly,
    hasUnread,
    wide,
    first,
  }: {
    unreadOnly: boolean;
    hasUnread: boolean;
    wide: boolean;
    first: boolean;
  },
) {
  if (unreadOnly || first) return true;
  if (category === "update") return wide;
  if (category === "system") return hasUnread;
  return true;
}

export const alerting = (notice: Notice) =>
  !!notice.gate_id && !notice.resolved_at;
export const resolvedGate = (notice: Notice) =>
  !!notice.gate_id && !!notice.resolved_at;

export function noticeActions(notice: Notice, archived: boolean) {
  const actions: InboxAction[] = [];
  if (!notice.read_at) actions.push("read");
  if (!archived) actions.push("done");
  else if (!resolvedGate(notice)) actions.push("reopen");
  return actions;
}

export const noticeActionKey = {
  read: "r",
  done: "e",
  reopen: "e",
} satisfies Record<InboxAction, string>;

export function noticeShortcut(key: string, notice: Notice, archived: boolean) {
  return (
    noticeActions(notice, archived).find(
      (action) => noticeActionKey[action] === key,
    ) ?? null
  );
}

export function pushState({
  vapid,
  needsHomeScreen,
  supported,
  enabled,
}: {
  vapid: boolean;
  needsHomeScreen: boolean;
  supported: boolean;
  enabled: boolean | undefined;
}) {
  if (!vapid) return "notConfigured";
  if (needsHomeScreen) return "homeScreen";
  if (!supported) return "unsupported";
  if (enabled === undefined) return "pending";
  return enabled ? "enabled" : "disabled";
}
